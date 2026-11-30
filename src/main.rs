//! gerdr: a nested Wayland compositor that shows apps inside a single host
//! window. A sidebar lists workspaces (project folders); each workspace has
//! tabs. A workspace's first tab tiles Zed (top 70%) over a terminal (bottom
//! 30%); further tabs start with one terminal. Like herdr, any pane can be
//! split right or down; the new half gets a terminal in the workspace folder.
//! Terminals live in a herdr session of gerdr's own (see `herdr`), so they
//! keep running when gerdr quits and come back when it starts again. Any
//! other Wayland app can be launched into a split too (see `launch`); some,
//! Cursor by default, keep running when gerdr quits as well (see `keep`).

/// The toasts' part of `Gerdr` (`ui::toast::Ui`), borrowing only the fields it
/// needs: a group's method can take it beside `&mut gerdr.<group>`.
macro_rules! ui {
    ($gerdr:expr) => {
        $crate::ui::toast::Ui {
            toasts: &mut $gerdr.toasts,
            loop_handle: &$gerdr.loop_handle,
            chrome: &$gerdr.chrome,
        }
    };
}
mod agents;
mod ai_work;
mod bench;
mod chat;
mod chrome;
mod config;
mod feature;
mod features;
mod git;
mod github;
mod handlers;
mod inbox;
mod input;
mod keys;
mod machines;
mod nav;
mod overlay;
mod panes;
mod phone;
mod problems;
mod projects;
mod state;
mod sys;
mod text;
mod ui;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::{OsStr, OsString},
    io::Read,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use chrome::{
    AgentView, BarButton, Chrome, ChromeView, Density, Help, HelpHit, HelpPress, PlaceholderView,
    SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, SIDEBAR_WIDTH, TabView, Theme, ThemeMode, WorkspaceView,
    at_text, from_text,
};
use nav::frecency::Frecency;
use overlay::Overlay;
use panes::layout::{Dir, Node, SavedLeaf, SavedNode, Side};
use projects::hooks::Hook;
use projects::{PaneRecord, RunState, TabRecord, VenvSetting, WorkspaceRecord};
use smithay::{
    backend::{
        egl::EGLDevice,
        renderer::{ImportDma, damage::OutputDamageTracker, gles::GlesRenderer},
        winit::{self, WinitEvent, WinitGraphicsBackend},
    },
    desktop::{PopupManager, Space, Window, WindowSurfaceType},
    input::{Seat, SeatState, keyboard::Keycode, pointer::CursorIcon},
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, LoopSignal, PostAction, RegistrationToken,
            channel::{self, Channel},
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            Display, DisplayHandle, Resource,
            backend::{ClientData, ClientId, DisconnectReason, ObjectId},
            protocol::wl_surface::WlSurface,
        },
        winit::{platform::wayland::WindowAttributesExtWayland, window::WindowAttributes},
    },
    utils::{Logical, Point, Rectangle, Size, Transform},
    wayland::{
        compositor::{
            CompositorClientState, CompositorState, TraversalAction, with_states,
            with_surface_tree_downward,
        },
        cursor_shape::CursorShapeManagerState,
        dmabuf::{DmabufFeedbackBuilder, DmabufState},
        fractional_scale::{FractionalScaleManagerState, with_fractional_scale},
        output::OutputManagerState,
        selection::{
            data_device::DataDeviceState,
            ext_data_control::DataControlState as ExtDataControlState,
            primary_selection::PrimarySelectionState, wlr_data_control::DataControlState,
        },
        shell::xdg::{
            SurfaceCachedState, XdgShellState, XdgToplevelSurfaceData,
            decoration::XdgDecorationState,
        },
        shm::ShmState,
        socket::ListeningSocketSource,
        viewporter::ViewporterState,
    },
};
use sys::paths::tilde;
use ui::menu::{ContextMenu, MenuAction, MenuSpec};
use ui::rename::{Rename, RenameTarget};
use ui::toast::{Level, Toast};
use ui::tooltip::TooltipState;

/// Share of the content height given to Zed in the first tab, at start.
const TOP_RATIO: f64 = 0.7;
/// Share a split pane keeps; the new pane gets the rest.
const SPLIT_RATIO: f64 = 0.5;
/// Gap between the panes, in logical pixels.
const DIVIDER: i32 = 2;
/// How far from a divider (sidebar edge or pane gap) the pointer can grab it.
const GRAB: f64 = 4.0;
/// How far a held workspace row or tab must move before it is dragged.
const REORDER_START: f64 = 4.0;
/// Smallest pane size a divider drag leaves, and the app area width the
/// sidebar always leaves.
const MIN_PANE: i32 = 80;
/// How far right of a pane's bar or a sidebar row's start the menu its
/// key opens goes.
const MENU_KEY_INDENT: i32 = 8;
const REAP_INTERVAL: Duration = Duration::from_millis(500);
/// How often logs grown past their cap are started over.
const LOG_CUT_INTERVAL: Duration = Duration::from_secs(600);
/// How often the agent cards are refreshed from herdr, for what changes
/// without an event (terminal titles).
const AGENT_INTERVAL: Duration = Duration::from_secs(1);
/// A frame that takes longer to draw is logged.
const SLOW_FRAME: Duration = Duration::from_millis(20);
/// A frame that takes longer is a lag the user saw: logged as a warning, at
/// most once every `LAG_LOG_EVERY`.
const LAG_FRAME: Duration = Duration::from_millis(100);
const LAG_LOG_EVERY: Duration = Duration::from_secs(10);
/// How often the Git status of the workspace folders that could have
/// changed is read again (see `GitWatch::due`).
const GIT_INTERVAL: Duration = Duration::from_secs(3);
/// How often the web pages' windows are asked where they are now (see
/// `web_pages`).
const WEB_INTERVAL: Duration = Duration::from_secs(3);
/// How long a window may still show up after the process we started exited
/// (the `zed` CLI hands the window off to an already running editor and quits).
const HANDOFF_GRACE: Duration = Duration::from_secs(10);
/// How long a tab stays hidden before its terminals' windows close, their
/// herdr panes running on: herdr draws for every attached window whenever
/// any pane changes, so many hidden ones keep it busy. They are attached
/// again as the tab shows (see `Gerdr::park_hidden`).
const PARK_AFTER: Duration = Duration::from_secs(60);
/// How long a parked terminal's window has to close: one going later went
/// for another reason, and closes its leaf as any would.
const PARK_CLOSE: Duration = Duration::from_secs(5);
/// How long a pane's shell must stay idle (or the pane gone) before the
/// command it ran is forgotten: panes dying while the machine shuts down
/// mustn't count.
const FORGET_IDLE: Duration = Duration::from_secs(10);
/// How long the tab layouts must differ from what was saved of them before
/// they are saved again: windows closing as the machine shuts down mustn't
/// count.
const TABS_SETTLE: Duration = Duration::from_secs(3);
/// How often the workspace records are brought up to date (see
/// `Gerdr::keep_records`).
const RECORDS_INTERVAL: Duration = Duration::from_secs(1);
/// How long the windows of a project switched away from (or of gerdr
/// quitting) have to close, say to save their work, before their processes
/// are ended.
const CLOSE_GRACE: Duration = Duration::from_millis(1500);
/// How long a new project's Zed waits, after that, for the old Zed to exit:
/// a `zed -n` would hand its window to it.
const ZED_EXIT_WAIT: Duration = Duration::from_secs(3);
/// How long a window started for a tab may take to show up before the
/// placeholder kept for it says so.
pub const EXPECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a web page's window opened through gerdr's extension stays out
/// of sight, its placeholder shown, for the extension to say the page is
/// on its way (see `Gerdr::booting`).
const WEB_PAGE_WAIT: Duration = Duration::from_secs(5);
/// How long an agent stays blocked, out of sight, before its notification
/// is sent again.
const BLOCKED_REMINDER: Duration = Duration::from_secs(60);
/// How long a restarted server may take to bring back all its workspaces.
const RESTORE_WAIT: Duration = Duration::from_secs(5);
/// How long after a server restart the commands saved for its panes are
/// kept whatever the panes look like: they are still being run again.
const RESTORE_PROTECT: Duration = Duration::from_secs(30);
/// How long a key is held before it repeats (ms), and how often it then
/// repeats (per second), for the apps and for gerdr's own popups.
pub const REPEAT_DELAY: u32 = 300;
pub const REPEAT_RATE: u32 = 30;

pub struct Pane {
    /// The pane's leaf in the tab's layout.
    pub id: u32,
    pub window: Window,
    /// The herdr pane it shows, for a terminal.
    pub herdr: Option<panes::herdr::PaneInfo>,
    /// The command it was launched with from the run prompt, for an app;
    /// for a web page, the link to where it is now (see `web_pages`).
    pub app_command: Option<String>,
    /// Neither started by gerdr nor by what it started: opened from a shell
    /// of the project's. Held for the project when switching away.
    pub stray: bool,
    /// Another window of the app kept running that this command started
    /// (see `keep`), which comes back to the pane by its title.
    pub window_of: Option<String>,
    /// The launched X11 app this window was taken for, while it may show a
    /// window of its own in its place (see `remove_window`).
    pub x11_app: Option<u32>,
    /// The pane shown as a chat, once that was asked for (see `chat`).
    pub chat: Option<Box<chat::PaneChat>>,
}

/// A pane's screen rows with their colours, as `panes::scrollback::parse_ansi`
/// reads them.
pub type ChatRows = Vec<(String, panes::scrollback::Styled)>;

/// A mode switch of an agent pane come back: its pane, the mode wanted,
/// and how it went (`chat::mode::switch`).
pub type ModeSwitched = (String, String, Result<(), String>);

/// What reads the chats panes show in their place (see `chat`), by herdr
/// pane. Their items, scroll and draft are each pane's own (`Pane::chat`).
#[derive(Default)]
pub struct Chats {
    /// The thread reading transcripts, started the first time a chat shows.
    pub tail: Option<chat::tail::Tail>,
    /// The panes it follows, with the agent session herdr said each holds
    /// when it was asked to: another one is followed afresh.
    pub followed: HashMap<String, Option<panes::herdr::AgentSession>>,
    /// How each chat's list moves (see `scroll`): its `top` follows it.
    pub scrolls: HashMap<String, ui::scroll::Scroll>,
    /// The screen rows each chat shows while its agent waits on the user,
    /// as handed to the painter (see `chat::PaneChat::waiting`).
    pub waiting: HashMap<String, Arc<ChatRows>>,
    /// The panes whose agent waits on a menu on its screen that herdr
    /// takes for idle (Cursor's questions, its plan's and its trust's
    /// menus): they count as waiting (`mark_agent_statuses`).
    pub screen_waits: HashSet<String>,
    /// Where the reads of those rows come back; set up the first time.
    pub rows_tx: Option<channel::Sender<(String, Result<ChatRows, String>)>>,
    /// The panes whose rows are being read, and when each was last asked.
    pub reading: HashSet<String>,
    pub read_at: HashMap<String, Instant>,
    /// The pane whose list's scrollbar is held.
    pub bar_drag: Option<String>,
    /// The pane whose words a held press selects, and since when it is
    /// held past the list's top or bottom (`ui::scrolling::edge_steps`).
    pub text_drag: Option<String>,
    pub text_edge: Option<(Instant, f64)>,
    /// The panes showing their chat as last arranged: an agent coming or
    /// going changes that.
    pub shown: HashSet<String>,
    /// What the agents say live, and the asks waiting (`chat::live`).
    pub live: chat::live::Hub,
    /// When each agent's turn began, by pane: for the chats' and the
    /// phone's working rows.
    pub turns: HashMap<String, chat::Turn>,
    /// The side questions asked of each pane's agent this run, as followed
    /// (`chat::btw`): kept for the chat's rows and the phone's card.
    pub sides: HashMap<String, Vec<chat::btw::Side>>,
    /// Where those followed come back; set up the first time.
    pub sides_tx: Option<channel::Sender<(String, usize, chat::btw::Side)>>,
    /// Where lines for agents go to be typed, off the compositor's thread
    /// (`chat::view`).
    pub(crate) lines_tx: Option<std::sync::mpsc::Sender<chat::LineJob>>,
    /// The mode each agent's screen last said it is in (`chat::mode`), by
    /// pane, and the panes whose agent is being switched to another.
    pub modes: HashMap<String, String>,
    pub switching: HashSet<String>,
    /// The panes whose agent's own model menu was asked for (`/model`
    /// sent), when: their screen is read often till it shows.
    pub model_asked: HashMap<String, std::time::Instant>,
    /// The panes whose agent's effort was asked for in its model menu
    /// (Codex): Enter on its current model there shows its efforts.
    pub effort_asked: HashMap<String, std::time::Instant>,
    /// Where those switches come back to, as (pane, mode, how it went).
    pub mode_tx: Option<channel::Sender<ModeSwitched>>,
}

/// A process we started for a tab whose window hasn't shown up yet.
pub struct Expected {
    /// `None` while queued: windows told apart by app_id only are started
    /// one at a time (see `launch_next`).
    pub pid: Option<u32>,
    /// Lowercase substring of the app_id, for windows not opened by `pid`
    /// or a process it started (the `zed` CLI hands off to a separate editor
    /// process, Ghostty and Alacritty to gerdr's own; see `launch`). Empty
    /// for any other app launched by command: only its own processes'
    /// windows count. A web app's names its site (see `launch`).
    pub app_id: String,
    /// The layout leaf kept free for the window.
    pub pane: u32,
    /// Whether the window takes keyboard focus when it shows up.
    pub focus: bool,
    /// When `pid` exited; the expectation is dropped `HANDOFF_GRACE` later.
    pub exited: Option<Instant>,
    /// The herdr pane the window will show, for a terminal.
    pub herdr: Option<panes::herdr::PaneInfo>,
    /// The command it was launched with from the run prompt, for an app.
    pub app_command: Option<String>,
    /// When the process was started (or queued).
    pub started: Instant,
    /// The process has run for `EXPECT_TIMEOUT` without a window, or (a
    /// Zed's) exited without one (see `reap_children`); the placeholder says
    /// so and offers to retry or close. Without a pid, it is waited for no
    /// more (see `Expected::is_stopped`).
    pub timed_out: bool,
    /// A Zed window of the pane went away without gerdr closing it (see
    /// `remove_window`): its placeholder says so.
    pub closed: bool,
    /// The app runs on the project's server of apps kept running (see
    /// `keep`): its window comes through that server's client.
    pub kept: bool,
    /// For another window of a kept app (see `Pane::window_of`): the
    /// command that started the app, and the window's title as saved.
    pub window_of: Option<(String, String)>,
    /// Not started yet, as it keeps its logins in the keyring, which is
    /// locked (see `keyring`): started once it is open.
    pub held: bool,
    /// An X11 app that already showed a window, which closed while the app
    /// runs on (see `remove_window`). If no other comes, it quit or doesn't
    /// want one, and that is nothing to report.
    pub showed_window: bool,
    /// A terminal of a tab hidden for `PARK_AFTER`: its window was closed,
    /// and it is attached again once the tab shows (see `Gerdr::park_hidden`).
    pub parked: bool,
    /// The pane's chat (see `Pane::chat`), kept while its window is to come:
    /// parked, or restored shown as a chat.
    pub chat: Option<Box<chat::PaneChat>>,
}

impl Expected {
    fn new(pid: Option<u32>, app_id: &str, pane: u32, focus: bool) -> Self {
        Self {
            pid,
            app_id: app_id.to_owned(),
            pane,
            focus,
            exited: None,
            herdr: None,
            app_command: None,
            started: Instant::now(),
            timed_out: false,
            closed: false,
            kept: false,
            window_of: None,
            held: false,
            showed_window: false,
            parked: false,
            chat: None,
        }
    }

    /// Whether nothing is started for it, nor will be, until its placeholder's
    /// Retry: a Zed that didn't start or whose window went away. Its leaf is
    /// kept so the layout stays.
    fn is_stopped(&self) -> bool {
        self.pid.is_none() && self.timed_out
    }

    /// Whether, at `now`, the process has run for `EXPECT_TIMEOUT` with
    /// no window yet: it was started (not queued), still runs, and the
    /// wait is up.
    fn is_overdue(&self, now: Instant) -> bool {
        self.pid.is_some()
            && self.exited.is_none()
            && now.duration_since(self.started) > EXPECT_TIMEOUT
    }

    /// Whether it is a launched app still waiting for its window, which may
    /// come through the X11 bridge (see `x11`).
    fn waits_for_x11_window(&self) -> bool {
        self.pid.is_some() && self.exited.is_none() && self.is_launched_app()
    }

    /// Whether it is an app the user started: one that gives no app_id to
    /// wait for, and isn't a terminal or a kept app's.
    fn is_launched_app(&self) -> bool {
        self.app_id.is_empty()
            && self.app_command.is_some()
            && self.herdr.is_none()
            && !self.kept
            && self.window_of.is_none()
    }

    /// What the placeholder for its window says is starting.
    fn label(&self) -> String {
        let program = |command: &str| {
            command
                .split_whitespace()
                .next()
                .map(|p| p.rsplit('/').next().unwrap_or(p).to_owned())
        };
        match self.app_id.as_str() {
            "zed" => "Zed".into(),
            "alacritty" | "ghostty" => "terminal".into(),
            "" => self
                .app_command
                .as_deref()
                .or(self.window_of.as_ref().map(|(command, _)| command.as_str()))
                .and_then(program)
                .unwrap_or_else(|| "app".into()),
            // A browser's app window is named by its id, not for people.
            other
                if other.contains(panes::web_control::EXTENSION_ID)
                    || other.starts_with("chrome-")
                    || other.starts_with("chromium-") =>
            {
                "the browser".into()
            }
            other => other.to_owned(),
        }
    }

    /// A terminal started as `pid`, showing the herdr pane `herdr` if any.
    fn terminal(pid: u32, pane: u32, focus: bool, herdr: Option<panes::herdr::PaneInfo>) -> Self {
        Self {
            herdr,
            ..Self::new(Some(pid), "alacritty", pane, focus)
        }
    }
}

pub struct Tab {
    /// Which tab it is, unique while gerdr runs (see `nav_history`).
    pub id: u64,
    /// Where the panes go: one leaf per window, shown or still expected.
    pub layout: Option<Node>,
    pub panes: Vec<Pane>,
    pub expected: Vec<Expected>,
    /// Window that gets keyboard focus when the tab is shown.
    pub focused: Option<Window>,
    /// Its panes in the order they last had the focus, the latest at the
    /// end (see `panes::layout::neighbor`).
    pub recent: Vec<u32>,
    /// The name it was given, shown ahead of the title derived from what
    /// runs in it.
    pub label: Option<String>,
    /// The pane filling the whole tab, if any (see `Tab::zoomed`).
    pub zoom: Option<Zoom>,
    /// What it holds.
    pub kind: TabKind,
    /// When it was last seen shown (see `Gerdr::park_hidden`).
    pub last_shown: Option<Instant>,
}

/// What a tab holds, and so the rules it goes by.
#[derive(Debug, Default)]
pub enum TabKind {
    /// Panes: every tab but those below.
    #[default]
    Panes,
    /// The feature panel: first in a feature's workspace, with no panes,
    /// and never closed or moved (see `feature_workspace`).
    Feature,
    /// A feature's file, its review and its page (see `doc_tab`): closed
    /// and moved as any tab, but no pane comes to it from elsewhere.
    Review(Box<features::doc_tab::ReviewTab>),
}

impl Tab {
    /// Whether it is a feature's panel tab.
    pub fn is_feature(&self) -> bool {
        matches!(self.kind, TabKind::Feature)
    }

    /// Whether panes may open in it or move to it. A tab that takes none
    /// stays without any.
    pub fn takes_panes(&self) -> bool {
        matches!(self.kind, TabKind::Panes)
    }

    /// A feature's file's, if it is that.
    pub fn review(&self) -> Option<&features::doc_tab::ReviewTab> {
        match &self.kind {
            TabKind::Review(review) => Some(review),
            _ => None,
        }
    }

    /// `review`, to change.
    pub fn review_mut(&mut self) -> Option<&mut features::doc_tab::ReviewTab> {
        match &mut self.kind {
            TabKind::Review(review) => Some(review),
            _ => None,
        }
    }

    /// Whether it can be closed.
    pub fn closes(&self) -> bool {
        !self.is_feature()
    }

    /// Whether it can be moved along the tab strip.
    pub fn moves(&self) -> bool {
        !self.is_feature()
    }

    /// Whether, at `now`, its terminals are parked: it has been hidden for
    /// `PARK_AFTER`. Shown, or seen for the first time, it counts as seen.
    fn park_due(&mut self, shown: bool, now: Instant) -> bool {
        let since = self.last_shown.get_or_insert(now);
        if shown {
            *since = now;
        }
        now.duration_since(*since) >= PARK_AFTER
    }
}

impl Default for Tab {
    /// An empty tab, with an id of its own.
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            layout: None,
            panes: Vec::new(),
            expected: Vec::new(),
            focused: None,
            recent: Vec::new(),
            label: None,
            zoom: None,
            kind: TabKind::Panes,
            last_shown: None,
        }
    }
}

/// Where tab `id` is among `workspaces`: its workspace and its place there.
fn tab_place(workspaces: &[Workspace], id: u64) -> Option<(usize, usize)> {
    workspaces
        .iter()
        .enumerate()
        .find_map(|(w, ws)| Some((w, ws.tabs.iter().position(|tab| tab.id == id)?)))
}

/// Where the tab at `from` among `tabs` goes when moved to `to`: the
/// feature panel's tab stays first, and the others stay after it. `None`
/// when it stays where it is.
fn tab_move_target(tabs: &[Tab], from: usize, to: usize) -> Option<usize> {
    let to = match tabs.first().is_some_and(Tab::is_feature) {
        true => to.max(1),
        false => to,
    };
    let moves = tabs.get(from).is_none_or(Tab::moves);
    (moves && to != from && to < tabs.len()).then_some(to)
}

/// A pane zoomed to fill its tab, with the layout it was zoomed in: any
/// change to the layout (a split, a close, a move) ends the zoom.
pub struct Zoom {
    pane: u32,
    layout: Node,
}

impl Tab {
    /// A tab holding one terminal, started as `pid`, in pane `id`.
    fn terminal(pid: u32, id: u32, herdr: Option<panes::herdr::PaneInfo>) -> Self {
        Self {
            layout: Some(Node::Leaf(id)),
            expected: vec![Expected::terminal(pid, id, true, herdr)],
            ..Default::default()
        }
    }

    /// The herdr panes of the tab: shown, then still starting.
    fn herdr_panes(&self) -> impl Iterator<Item = &panes::herdr::PaneInfo> {
        self.panes
            .iter()
            .filter_map(|p| p.herdr.as_ref())
            .chain(self.expected.iter().filter_map(|e| e.herdr.as_ref()))
    }

    /// The herdr tab this one mirrors, while it has herdr panes.
    fn herdr_tab_id(&self) -> Option<&str> {
        self.herdr_panes().next().map(|p| p.tab_id.as_str())
    }

    /// The herdr pane a new split goes next to: the focused one if it is a
    /// terminal, else the last one.
    fn herdr_split_target(&self) -> Option<&panes::herdr::PaneInfo> {
        let focused = self
            .focused
            .as_ref()
            .and_then(|w| self.panes.iter().find(|p| &p.window == w));
        focused
            .and_then(|p| p.herdr.as_ref())
            .or_else(|| self.herdr_panes().last())
    }

    /// The herdr pane the tab's restart marker and toggle are about: the
    /// focused one if it is a terminal, else the first.
    fn restart_target(&self) -> Option<&panes::herdr::PaneInfo> {
        let focused = self
            .focused
            .as_ref()
            .and_then(|w| self.panes.iter().find(|p| &p.window == w));
        focused
            .and_then(|p| p.herdr.as_ref())
            .or_else(|| self.herdr_panes().next())
    }

    /// What to remember of the tab: its layout, with each leaf named by what
    /// fills it. Windows gerdr can't bring back are left out.
    fn save(&self) -> Option<TabRecord> {
        // A file's tab comes back on its file (`doc`): its layout holds
        // nothing to start.
        if let Some(review) = self.review() {
            let doc = review.wd.doc()?;
            return Some(TabRecord {
                herdr_tab: None,
                layout: SavedNode::Leaf(SavedLeaf::App {
                    command: String::new(),
                }),
                label: None,
                doc: Some(features::doc_tab::DocRecord {
                    file: doc.file,
                    mode: review.mode,
                }),
            });
        }
        let leaf = |id: u32| match self.panes.iter().find(|p| p.id == id) {
            Some(p) => match &p.window_of {
                Some(command) => Some(SavedLeaf::Window {
                    command: command.clone(),
                    title: window_title(&p.window).unwrap_or_default(),
                }),
                None => saved_leaf(
                    p.herdr.as_ref(),
                    p.app_command.as_deref(),
                    is_zed(&p.window),
                    p.chat.as_ref().is_some_and(|c| c.shown),
                ),
            },
            None => {
                let e = self.expected.iter().find(|e| e.pane == id)?;
                match &e.window_of {
                    Some((command, title)) => Some(SavedLeaf::Window {
                        command: command.clone(),
                        title: title.clone(),
                    }),
                    None => saved_leaf(
                        e.herdr.as_ref(),
                        e.app_command.as_deref(),
                        e.app_id == "zed",
                        e.chat.as_ref().is_some_and(|c| c.shown),
                    ),
                }
            }
        };
        Some(TabRecord {
            doc: None,
            herdr_tab: self.herdr_tab_id().map(str::to_owned),
            layout: self.layout.as_ref()?.save(&leaf)?,
            label: self.label.clone(),
        })
    }

    /// The herdr pane pane `id` shows, if it is a terminal.
    fn herdr_pane(&self, id: u32) -> Option<&panes::herdr::PaneInfo> {
        self.panes.iter().find(|p| p.id == id)?.herdr.as_ref()
    }

    /// Whether pane `id` has a bar over it: a terminal's, to restart and
    /// stop what runs in it, or an app's (see `pane_control`).
    fn has_bar(&self, id: u32) -> bool {
        self.panes.iter().any(|p| p.id == id)
    }

    /// Where the window of pane `id` goes in its place `rect`: under its
    /// bar, which keeps the top of it (see `chrome::pane_bar_rects`).
    fn window_rect(&self, id: u32, rect: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        if self.has_bar(id) {
            chrome::pane_bar_rects(rect).1
        } else {
            rect
        }
    }

    fn window(&self, id: u32) -> Option<&Window> {
        self.panes.iter().find(|p| p.id == id).map(|p| &p.window)
    }

    fn focused_id(&self) -> Option<u32> {
        let focused = self.focused.as_ref()?;
        self.panes
            .iter()
            .find(|p| &p.window == focused)
            .map(|p| p.id)
    }

    /// Panes that have a window, in layout order.
    fn shown(&self) -> Vec<u32> {
        self.layout
            .as_ref()
            .map_or(Vec::new(), Node::leaves)
            .into_iter()
            .filter(|id| self.window(*id).is_some())
            .collect()
    }

    /// The pane filling the whole tab: the zoomed one, while the layout is
    /// still the one it was zoomed in.
    fn zoomed(&self) -> Option<u32> {
        let zoom = self.zoom.as_ref()?;
        (self.layout.as_ref() == Some(&zoom.layout)).then_some(zoom.pane)
    }

    /// Zoom pane `id` to fill the tab, or end the zoom if it is zoomed. A
    /// tab of one pane has nothing to zoom over.
    fn toggle_zoom(&mut self, id: u32) {
        if self.zoomed() == Some(id) {
            self.zoom = None;
            return;
        }
        self.zoom = self
            .layout
            .clone()
            .filter(|l| l.leaves().len() > 1 && l.leaves().contains(&id))
            .map(|layout| Zoom { pane: id, layout });
    }

    /// What the zoom button on pane `id`'s bar does: unzoom (`Some(true)`)
    /// or zoom (`Some(false)`); none for a pane alone in its tab.
    fn bar_zoom(&self, id: u32) -> Option<bool> {
        let many = self.layout.as_ref().is_some_and(|l| l.leaves().len() > 1);
        many.then(|| self.zoomed() == Some(id))
    }

    /// Where the panes go in `area`: the zoomed one over all of it, else
    /// each to its place in the layout.
    fn rects(&self, area: Rectangle<i32, Logical>) -> Vec<(u32, Rectangle<i32, Logical>)> {
        // A file's page goes where its view leaves room, if it does.
        if let Some(review) = self.review() {
            return review
                .page
                .map_or_else(Vec::new, |page| self.layout_rects(page));
        }
        match self.zoomed() {
            Some(id) => vec![(id, area)],
            None => self.layout_rects(area),
        }
    }

    /// Where the panes go in `area` by the layout, zoomed or not.
    fn layout_rects(&self, area: Rectangle<i32, Logical>) -> Vec<(u32, Rectangle<i32, Logical>)> {
        self.layout
            .as_ref()
            .map_or(Vec::new(), |l| l.rects(area, DIVIDER))
    }

    /// Where the panes that have a window go in `area`.
    fn shown_rects(&self, area: Rectangle<i32, Logical>) -> Vec<(u32, Rectangle<i32, Logical>)> {
        self.with_window(self.rects(area))
    }

    /// Where the panes that have a window go in `area` by the layout, as
    /// if not zoomed.
    fn shown_layout_rects(
        &self,
        area: Rectangle<i32, Logical>,
    ) -> Vec<(u32, Rectangle<i32, Logical>)> {
        self.with_window(self.layout_rects(area))
    }

    /// The places in `rects` of panes that have a window.
    fn with_window(
        &self,
        rects: Vec<(u32, Rectangle<i32, Logical>)>,
    ) -> Vec<(u32, Rectangle<i32, Logical>)> {
        rects
            .into_iter()
            .filter(|(id, _)| self.window(*id).is_some())
            .collect()
    }

    /// Where the panes still waiting for their window go in `area`, with
    /// what is expected there.
    fn expected_rects(
        &self,
        area: Rectangle<i32, Logical>,
    ) -> Vec<(&Expected, Rectangle<i32, Logical>)> {
        self.rects(area)
            .into_iter()
            .filter(|(id, _)| self.window(*id).is_none())
            .filter_map(|(id, rect)| {
                let expected = self.expected.iter().find(|e| e.pane == id)?;
                Some((expected, rect))
            })
            .collect()
    }

    /// Split pane `target` (the focused one if `None`, else the last) and
    /// give the new half to `new`; an empty tab just gets `new`. `dir` `None`:
    /// split along the longer side.
    fn split(
        &mut self,
        target: Option<u32>,
        new: u32,
        dir: Option<Dir>,
        area: Rectangle<i32, Logical>,
    ) {
        let target = target
            .or_else(|| self.focused_id())
            .or_else(|| self.layout.as_ref()?.leaves().last().copied());
        let Some((target, layout)) = target.zip(self.layout.as_mut()) else {
            self.layout = Some(Node::Leaf(new));
            return;
        };
        let dir = dir.unwrap_or_else(|| {
            let rect = layout
                .rects(area, DIVIDER)
                .into_iter()
                .find(|(id, _)| *id == target)
                .map(|(_, r)| r);
            if rect.is_some_and(|r| r.size.h > r.size.w) {
                Dir::Down
            } else {
                Dir::Right
            }
        });
        if !layout.split(target, new, dir, SPLIT_RATIO) {
            // No such pane: give the new one half of the whole tab.
            let old = std::mem::replace(layout, Node::Leaf(new));
            *layout = Node::Split {
                dir,
                ratio: SPLIT_RATIO,
                first: Box::new(old),
                second: Box::new(Node::Leaf(new)),
            };
        }
    }
}

/// How a leaf is remembered: by the herdr pane it shows (and whether as
/// its `chat`), the command an app was launched with, or as the
/// workspace's Zed. A plain terminal (without herdr) can't come back.
fn saved_leaf(
    herdr: Option<&panes::herdr::PaneInfo>,
    app_command: Option<&str>,
    zed: bool,
    chat: bool,
) -> Option<SavedLeaf> {
    if let Some(pane) = herdr {
        Some(SavedLeaf::Herdr {
            pane_id: pane.pane_id.clone(),
            chat,
        })
    } else if let Some(command) = app_command {
        Some(SavedLeaf::App {
            command: command.to_owned(),
        })
    } else {
        zed.then_some(SavedLeaf::Zed)
    }
}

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

/// The title `window` goes by.
fn window_title(window: &Window) -> Option<String> {
    with_states(window.toplevel()?.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()?
            .lock()
            .expect("toplevel data lock poisoned")
            .title
            .clone()
    })
}

/// The app_id `window` goes by, empty without one.
fn window_app_id(window: &Window) -> String {
    let Some(toplevel) = window.toplevel() else {
        return String::new();
    };
    with_states(toplevel.wl_surface(), |states| {
        let data = states.data_map.get::<XdgToplevelSurfaceData>()?;
        data.lock()
            .expect("toplevel data lock poisoned")
            .app_id
            .clone()
    })
    .unwrap_or_default()
}

fn process_exists(pid: u32) -> bool {
    // Safety: signal 0 sends nothing, it only asks whether the process exists.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

/// Whether `window` keeps one size whatever it is offered.
fn is_fixed_size(window: &Window) -> bool {
    let Some(toplevel) = window.toplevel() else {
        return false;
    };
    with_states(toplevel.wl_surface(), |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let state = cached.current();
        state.min_size.w > 0 && state.min_size == state.max_size
    })
}

/// Whether `window` is a Zed window.
fn is_zed(window: &Window) -> bool {
    window_app_id(window).to_ascii_lowercase().contains("zed")
}

/// A tab rebuilt from its saved layout.
#[derive(Debug, Default, PartialEq)]
struct RestoredTab {
    layout: Option<Node>,
    /// The leaves kept for Zed windows.
    zed: Vec<u32>,
    /// The leaves kept for apps, with the command to launch into each.
    apps: Vec<(u32, String)>,
    /// The leaves kept for other windows of apps kept running, with the
    /// command that started the app and the window's title.
    windows: Vec<(u32, String, String)>,
    /// The herdr panes' leaves saved shown as chats.
    chats: Vec<u32>,
}

/// Rebuild a tab from `saved`: each herdr pane in the leaf `ids` gives it,
/// Zed and apps in new leaves from `next`. Leaves with nothing to fill them
/// leave their space to their sibling.
fn restore_tab(saved: &SavedNode, ids: &HashMap<String, u32>, next: &mut u32) -> RestoredTab {
    let mut restored = RestoredTab::default();
    let mut new_leaf = || {
        *next += 1;
        *next
    };
    restored.layout = saved.restore(&mut |leaf| match leaf {
        SavedLeaf::Herdr { pane_id, chat } => {
            let id = ids.get(pane_id).copied();
            restored.chats.extend(id.filter(|_| *chat));
            id
        }
        SavedLeaf::Zed => {
            let id = new_leaf();
            restored.zed.push(id);
            Some(id)
        }
        SavedLeaf::App { command } => {
            let id = new_leaf();
            restored.apps.push((id, command.clone()));
            Some(id)
        }
        SavedLeaf::Window { command, title } => {
            let id = new_leaf();
            restored.windows.push((id, command.clone(), title.clone()));
            Some(id)
        }
    });
    restored
}

/// Whether `saved` holds exactly the herdr panes `live`.
fn same_panes(saved: &SavedNode, live: &HashSet<&str>) -> bool {
    let panes = saved.herdr_panes();
    panes.len() == live.len() && panes.iter().all(|p| live.contains(p))
}

/// The commands of the apps in `saved`, in layout order.
fn saved_apps(saved: &SavedNode) -> Vec<&str> {
    match saved {
        SavedNode::Leaf(SavedLeaf::App { command }) => vec![command.as_str()],
        SavedNode::Leaf(_) => Vec::new(),
        SavedNode::Split { first, second, .. } => {
            let mut apps = saved_apps(first);
            apps.extend(saved_apps(second));
            apps
        }
    }
}

/// The record of herdr pane `pane_id`: by its id, else by its place (tab
/// `tab`, pane `index` in it) if the record there is of no pane in `live`.
fn find_pane_record<'a>(
    records: &'a [PaneRecord],
    pane_id: &str,
    tab: usize,
    index: usize,
    live: &HashSet<&str>,
) -> Option<&'a PaneRecord> {
    records.iter().find(|r| r.pane_id == pane_id).or_else(|| {
        records
            .iter()
            .find(|r| r.tab == tab && r.index == index && !live.contains(r.pane_id.as_str()))
    })
}

/// What a round of herdr's reports changes in a pane's saved command.
#[derive(Clone, Debug, PartialEq)]
enum Note {
    /// Nothing.
    Keep,
    /// This, if it has none.
    Fill(projects::Captured),
    /// This instead.
    Set(projects::Captured),
    /// It runs nothing worth running again.
    Clear,
}

/// What `foreground` (`None`: herdr couldn't tell) changes in a pane's
/// saved command, given the process `leader` that led its foreground when
/// it was last noted, and whether its shell has been idle long enough to
/// forget its command (`idle_long`); and the leader to remember now.
/// A command is noted once per process: some rewrite their command line
/// once running (setproctitle). One that can't be read back then keeps
/// what was noted, as it may be the same program run again; one never run
/// again (see `projects::DENY`) is another program, and clears it.
fn leader_note(
    foreground: Option<projects::Foreground>,
    leader: Option<i32>,
    idle_long: bool,
) -> (Note, Option<i32>) {
    use projects::Foreground::{Busy, Idle, Untracked};
    match foreground {
        None => (Note::Keep, leader),
        Some(Idle) if idle_long => (Note::Clear, None),
        Some(Idle) => (Note::Keep, None),
        Some(Busy { pid, captured }) if leader == Some(pid) => (Note::Fill(captured), leader),
        Some(Busy { pid, captured }) => (Note::Set(captured), Some(pid)),
        Some(Untracked { pid, .. }) if leader == Some(pid) => (Note::Keep, leader),
        Some(Untracked { pid, denied: true }) => (Note::Clear, Some(pid)),
        Some(Untracked { pid, denied: false }) => (Note::Keep, Some(pid)),
    }
}

/// Bring the record of herdr pane `pane_id` (tab `tab`, pane `index` in it)
/// up to date with what runs in it, as `note` says. Returns whether it
/// changed.
fn note_pane(
    records: &mut Vec<PaneRecord>,
    pane_id: &str,
    (tab, index): (usize, usize),
    note: Note,
) -> bool {
    let existing = records.iter_mut().find(|r| r.pane_id == pane_id);
    let record = match (existing, &note) {
        (Some(record), _) => record,
        (None, Note::Fill(_) | Note::Set(_)) => {
            records.push(PaneRecord {
                pane_id: pane_id.to_owned(),
                ..Default::default()
            });
            records.last_mut().expect("just pushed")
        }
        (None, Note::Keep | Note::Clear) => return false,
    };
    let before = record.clone();
    record.tab = tab;
    record.index = index;
    match note {
        Note::Fill(_) if record.command.is_some() => {}
        Note::Fill(captured) | Note::Set(captured) => {
            record.command = Some(captured.command);
            record.cwd = captured.cwd;
            record.env = captured.env;
        }
        Note::Clear => {
            record.command = None;
            record.cwd = None;
            record.env.clear();
        }
        Note::Keep => {}
    }
    *record != before
}

/// Whether process group `group` still has processes.
fn group_alive(group: i32) -> bool {
    // Safety: signal 0 only checks.
    let found = unsafe { libc::kill(-group, 0) } == 0;
    found || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// The process group of `pid`.
fn group_of(pid: u32) -> i32 {
    // Safety: reads only.
    unsafe { libc::getpgid(pid as i32) }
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

/// What the notice says of a workspace's venv setting, once changed.
fn venv_notice(setting: &VenvSetting) -> String {
    match setting {
        VenvSetting::Auto => "New shells here activate the venv they find".into(),
        VenvSetting::Off => "New shells here activate no venv".into(),
        VenvSetting::Path(path) => format!("New shells here activate {}", path.display()),
    }
}

/// What the welcome screen says of a project with workspaces in `dirs`:
/// "3 workspaces · ~/Work/aft", or "empty".
fn project_detail(dirs: &[&Path], home: Option<&Path>) -> String {
    let count = match dirs.len() {
        0 => return "empty".into(),
        1 => "1 workspace".to_owned(),
        n => format!("{n} workspaces"),
    };
    match common_dir(dirs).filter(|d| d.parent().is_some()) {
        Some(dir) => format!(
            "{count} · {}",
            sys::paths::display(&dir, home, projects::list::PATH_CHARS)
        ),
        None => count,
    }
}

const USAGE: &str = "\
usage: gerdr [--project <name>] [--attach] [--] [folder…]
  --project <name>  show this project (created if new)
  --attach          join a project even if another gerdr has it open
  --phone [port]    serve the phone view on localhost (default 8390)
  -h, --help        show this help
  -V, --version     show the version

files:
  settings  $XDG_CONFIG_HOME/gerdr/config.toml (~/.config/gerdr/config.toml)
  projects  ~/.local/share/gerdr/projects/<id>.json and state.json
  log       $XDG_STATE_HOME/gerdr/gerdr.log (~/.local/state/gerdr/gerdr.log)
";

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

/// A folder with its own windows and tabs: a project (Zed and terminals) or
/// a plain terminal workspace.
pub struct Workspace {
    pub dir: PathBuf,
    pub kind: WorkspaceKind,
    /// The folder's name, shown in the sidebar.
    pub name: String,
    pub tabs: Vec<Tab>,
    pub active_tab: usize,
    /// The id of the shown project's record of it (see
    /// `Gerdr::new_workspace`); empty without a project.
    pub record: String,
    /// Whether it was folded (`Some(true)`) or unfolded by hand in the
    /// sidebar this run; else its record says, else it folds while quiet.
    pub folded: Option<bool>,
    /// Whether it shows among the project's sides (see `groups_in_order`).
    pub side: bool,
}

impl Workspace {
    /// The herdr workspace this one mirrors, while it has herdr panes.
    fn herdr_id(&self) -> Option<&str> {
        self.tabs
            .iter()
            .flat_map(Tab::herdr_panes)
            .next()
            .map(|p| p.workspace_id.as_str())
    }

    fn new(dir: PathBuf, kind: WorkspaceKind) -> Self {
        let name = if home_dir().is_some_and(|home| home == dir) {
            "~".into()
        } else {
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| dir.display().to_string())
        };
        Self {
            dir,
            kind,
            name,
            tabs: Vec::new(),
            active_tab: 0,
            record: String::new(),
            folded: None,
            side: false,
        }
    }
}

/// A project to show once its start commands are done, and the folders to
/// open in it (see `enter_project`).
#[derive(Debug)]
pub struct PendingEnter {
    id: String,
    pick: bool,
    folders: Vec<PathBuf>,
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
    /// Open the scrollback viewer over the focused terminal, to select
    /// and copy more of its output than a screen.
    Scrollback,
    /// The focused agent pane shown as a chat, or its screen again (see
    /// `chat`).
    ToggleChat,
    /// Open the stats panel on the features' AI work, or close it again.
    AiStats,
    /// Give the keys to the criteria strip over the sandbox's app shown,
    /// unfolded, or back to the app (see `criteria_strip`).
    Criteria,
    /// Read the project files again, after one was edited by hand.
    ReloadProjects,
    /// Ask whether to keep the project running, and quit.
    Quit,
}

/// A divider that can be dragged with the mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drag {
    /// The sidebar's right edge.
    Sidebar,
    /// The line between the repositories panel's tree and its detail.
    ReposSplit,
    /// The gap between a file's review and its preview (see `doc_tab`).
    DocSplit,
    /// The gap between two panes of the shown tab: the split at `path`.
    Split { path: Vec<bool>, dir: Dir },
}

/// The active workspace's row, the active tab or a pane, held with the
/// left button to drag it to another place.
#[derive(Clone, Copy, Debug)]
pub struct Reorder {
    pub what: Reorderable,
    /// Where the button went down.
    pub from: Point<f64, Logical>,
    /// The pointer moved far enough from `from` to drag.
    pub moving: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reorderable {
    Workspace,
    Tab,
    /// Pane `id` of the shown tab, held by its bar; it lands where it is
    /// dropped (see `pane_drag`).
    Pane(u32),
}

/// A window's size when asked to change it, and its place then (see
/// `Gerdr::pending_place`).
pub type PendingPlace = (Size<i32, Logical>, Point<i32, Logical>);

pub struct Gerdr {
    pub start_time: Instant,
    pub display_handle: DisplayHandle,
    pub loop_signal: LoopSignal,
    pub loop_handle: LoopHandle<'static, Gerdr>,
    pub backend: WinitGraphicsBackend<GlesRenderer>,
    pub output: Output,
    pub space: Space<Window>,
    pub popups: PopupManager,

    /// Toplevels created but not yet committed (app_id unknown until first commit).
    pub unplaced: Vec<Window>,
    pub workspaces: Vec<Workspace>,
    pub active_workspace: usize,
    pub chrome: Chrome,
    /// How close the user is to the inotify limit (see `inotify_limit`).
    pub inotify: sys::inotify_limit::Watch,
    /// Other machines, and the dialog connecting one (see `machines`).
    pub machines: machines::Machines,
    /// The features of every project, and the dialog and panel on them.
    pub features: features::Features,
    /// Each feature's code review counts, once read (see `feature_diff`).
    pub code_reviews: features::stages::code_review::Lines,
    pub sidebar_width: i32,
    /// The next pane id to hand out.
    pub next_pane: u32,
    /// How far the sidebar's rows are scrolled up, in logical pixels, and
    /// the active workspace they were last scrolled to show.
    pub sidebar_scroll: ui::scroll::Scroll,
    pub sidebar_shown: Option<usize>,
    /// Where each pane bar stands between hidden and shown.
    /// Where a window goes once it has drawn a new size, by its surface:
    /// the size it had when asked, and its place then. A window that is
    /// to move and change size at once (a pane bar taking or giving back
    /// its room) stays put until then, so its old buffer never shows at
    /// the new place and jumps again when the new one comes.
    pub pending_place: HashMap<ObjectId, PendingPlace>,

    pub socket_name: OsString,
    /// The X display for apps that speak only X11.
    pub x11: panes::x11::Bridge,
    /// The folder of the project's Zed and VS Code data (see
    /// `panes::launch::instance_dir`).
    pub instance_dir: PathBuf,
    /// The data dir of the project's Zed, which all its workspaces run in
    /// (see `panes::launch::zed_data_dir`).
    pub zed_data: PathBuf,
    /// The test runs seen in herdr's panes, a run each (see `test_runs`).
    pub test_runs: Vec<agents::test_runs::TestRun>,
    /// The worktrees popup and what is being done to worktrees.
    pub worktrees: git::worktrees::Worktrees,
    /// The repositories panel and its batches.
    pub repos: git::repos::Repos,
    /// The inbox panel and what it reads for itself (see `inbox`).
    pub inbox: inbox::Inbox,
    /// The criteria strip over a sandbox's app, and what it holds.
    pub criteria_strip: features::stages::criteria_strip::CriteriaStrip,
    /// What reads the chats panes show in their place (see `chat`).
    pub chats: Chats,
    /// What each agent is doing, and since when it has been, for the
    /// inbox's ages.
    pub agent_since: HashMap<agents::AgentKey, (panes::herdr::AgentStatus, Instant)>,

    /// The projects gerdr knows, and what it remembers of them.
    pub projects: projects::Store,
    /// The project shown, by id; `None` before one is open.
    pub project: Option<String>,
    /// The file's tab showing as of the last frame, by id: one coming to
    /// show reads its file again (see `doc_tab`).
    pub doc_tab_shown: Option<u64>,
    /// The review's share of a file's tab's width beside its page.
    pub doc_share: f64,
    /// The notes shown over the apps, oldest first (see `toast`).
    pub toasts: VecDeque<Toast>,
    /// Counts the times gerdr's processes were ended, to name the Ghostty
    /// and Alacritty gerdr starts next apart from those on their way out
    /// (see `launch`).
    pub shared_generation: u32,
    /// The projects whose file was reloaded while they weren't running: they
    /// take its workspace order and labels when they start.
    pub order_pending: HashSet<String>,
    /// The errors the services print (see `services`).
    pub service_errors: projects::services::ServiceErrors,
    /// Where those jobs report; `None` until set up.
    pub pane_job_tx: Option<channel::Sender<panes::control::JobEvent>>,
    /// Windows opened by the shells of projects not shown, by project id
    /// (`""` for windows of no known project while none is shown): shown
    /// once their project is.
    pub held: HashMap<String, Vec<Window>>,
    /// Windows of web pages opened through gerdr's extension, and since
    /// when, kept out of sight until the extension says where their page
    /// is: until then the browser shows its boot page, or a refusal of it
    /// when it starts (see `web_control`). Placed then, or once
    /// `WEB_PAGE_WAIT` is up (see `place_booting`).
    pub booting: Vec<(Window, Instant)>,
    /// Windows of panes gerdr was asked to close (see `close_panes`): a Zed
    /// one leaves no placeholder when it goes (see `remove_window`).
    pub closing: Vec<Window>,
    /// Windows of terminals closed to park them (see `park_hidden`): each
    /// leaves its leaf waiting for its tab to show.
    pub parking: Vec<(Window, Instant)>,
    /// The features' AI work, kept as it happens (see `ai_work`).
    pub ai_work: ai_work::Live,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub xdg_decoration_state: XdgDecorationState,
    pub shm_state: ShmState,
    pub dmabuf_state: DmabufState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Gerdr>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    pub data_control_state: DataControlState,
    pub ext_data_control_state: ExtDataControlState,
    /// Clipboard bridge to the host; `None` if the host doesn't support it.
    pub host_clipboard: Option<sys::clipboard::HostClipboard>,
    pub viewporter_state: ViewporterState,
    pub fractional_scale_state: FractionalScaleManagerState,
    pub cursor_shape_state: CursorShapeManagerState,
    pub seat: Seat<Gerdr>,
    pub launcher: state::Launcher,
    pub settings: state::Settings,
    /// The UI model (see `ui::keys`).
    pub ui: ui::keys::Ui,
    /// The key held over an overlay, and the timer repeating it.
    pub key_repeat: Option<(
        smithay::input::keyboard::Keycode,
        smithay::reexports::calloop::RegistrationToken,
    )>,
    pub mouse: state::Mouse,
    pub hover: state::Hover,
    pub overlays: state::Overlays,
    pub ci: state::CiWatch,
    pub git: state::GitWatch,
    pub nav: state::Nav,
    pub keep: state::Keep,
    pub procs: state::Procs,
    pub life: state::Life,
    pub web: state::Web,
    pub cursor: state::CursorWatch,
    pub notices: state::Notices,
    pub session: state::Session,
}

impl Gerdr {
    /// Something went wrong that the user must fix (a tool missing, a file
    /// unreadable): kept in the problems list under `source` (and so in the
    /// log), and said in an error toast that opens the log.
    pub fn report_problem(&mut self, source: &'static str, text: String) {
        problems::report(source, text.clone());
        let open_log = ("Open log".to_owned(), MenuAction::OpenLog);
        self.toast_with(text, Level::Error, Some(open_log));
    }

    pub fn output_size(&self) -> Size<i32, Logical> {
        let mode = self
            .output
            .current_mode()
            .expect("the output is given a mode before the loop runs");
        mode.size.to_f64().to_logical(self.scale()).to_i32_round()
    }

    pub fn scale(&self) -> f64 {
        self.output.current_scale().fractional_scale()
    }

    /// Draw at the host window's scale times the `[ui] zoom`: the chrome
    /// and the panes grow together, as on a monitor scaled up. The panes
    /// hear of it when next arranged.
    pub fn rescale(&mut self) {
        let host_scale = self.backend.window().scale_factor();
        let scale = host_scale * f64::from(self.settings.zoom) / 100.0;
        self.output
            .change_current_state(None, None, Some(Scale::Fractional(scale)), None);
    }

    /// Where the panes go: right of the sidebar, below the tab strip,
    /// above the footer.
    fn content_rect(&self) -> Rectangle<i32, Logical> {
        let size = self.output_size();
        let (x, y) = (self.sidebar_width, self.settings.tab_strip_height());
        let h = size.h - y - self.footer_height();
        Rectangle::new((x, y).into(), ((size.w - x).max(1), h.max(1)).into())
    }

    /// How high the sidebar is: down to the footer.
    pub fn sidebar_height(&self) -> i32 {
        (self.output_size().h - self.footer_height()).max(1)
    }

    /// The divider within grabbing distance of `pos`, if any.
    pub fn divider_at(&self, pos: Point<f64, Logical>) -> Option<Drag> {
        // Over the repositories panel only its own line between the tree
        // and the detail, and the gap beside its preview.
        if let Some(layout) = self.repos_drawn().filter(|_| self.repos.is_open()) {
            let on = layout.splitter.to_f64().contains(pos)
                && layout.sheet.is_none()
                && layout.branch_menu.is_none()
                && self.overlays.context_menu.is_none();
            return on.then_some(Drag::ReposSplit);
        }
        if let Some(drag) = self.doc_gap_at(pos) {
            return Some(drag);
        }
        if (pos.x - self.sidebar_width as f64).abs() <= GRAB
            && !self.on_sidebar_bar(pos)
            && !self.on_footer(pos)
        {
            return Some(Drag::Sidebar);
        }
        // A zoomed pane covers the dividers.
        let tab = self.tab().filter(|t| t.zoomed().is_none())?;
        let divider = tab
            .layout
            .as_ref()?
            .dividers(self.content_rect(), DIVIDER)
            .into_iter()
            .find(|d| d.near(pos, GRAB))?;
        Some(Drag::Split {
            path: divider.path,
            dir: divider.dir,
        })
    }

    /// Move the dragged divider to the pointer at `pos` and resize the panes.
    pub fn drag_to(&mut self, drag: &Drag, pos: Point<f64, Logical>) {
        let size = self.output_size();
        match drag {
            Drag::Sidebar => {
                let max = at_text(SIDEBAR_MAX_WIDTH).min(size.w - MIN_PANE);
                let min = at_text(SIDEBAR_MIN_WIDTH);
                self.sidebar_width = (pos.x.round() as i32).min(max).max(min);
            }
            Drag::ReposSplit => self.repos_drag_to(pos),
            Drag::DocSplit => self.doc_drag_to(pos),
            Drag::Split { path, dir } => {
                let area = self.content_rect();
                let ws = &mut self.workspaces[self.active_workspace];
                let Some(layout) = ws
                    .tabs
                    .get_mut(ws.active_tab)
                    .and_then(|t| t.layout.as_mut())
                else {
                    return;
                };
                let Some(split) = layout
                    .dividers(area, DIVIDER)
                    .into_iter()
                    .find(|d| &d.path == path)
                else {
                    return;
                };
                let (start, len, at) = match dir {
                    Dir::Right => (split.area.loc.x, split.area.size.w, pos.x),
                    Dir::Down => (split.area.loc.y, split.area.size.h, pos.y),
                };
                // Leave both sides at least MIN_PANE, or half each without room for that.
                let room = (len - DIVIDER).max(1);
                let first = (at.round() as i32 - start)
                    .clamp(MIN_PANE.min(room / 2), (room - MIN_PANE).max(room / 2));
                layout.set_ratio(path, first as f64 / room as f64);
            }
        }
        self.arrange();
    }

    /// Move the held workspace or tab (the active one) to the place under
    /// the pointer at `pos`.
    pub fn reorder_to(&mut self, what: Reorderable, pos: Point<f64, Logical>) {
        match what {
            Reorderable::Workspace => {
                let Some(layout) = self.sidebar_drawn() else {
                    return;
                };
                let to = chrome::workspace_slot(&layout.blocks, self.active_workspace, pos.y);
                let to = self.kept_slot(self.active_workspace, to);
                move_item(&mut self.workspaces, &mut self.active_workspace, to);
            }
            Reorderable::Tab => {
                let to = self.tab_slot_at(pos.x);
                let Some(ws) = self.workspaces.get_mut(self.active_workspace) else {
                    return;
                };
                if let Some(to) = tab_move_target(&ws.tabs, ws.active_tab, to) {
                    move_item(&mut ws.tabs, &mut ws.active_tab, to);
                }
            }
            // A pane only lands when dropped; meanwhile, where it would.
            Reorderable::Pane(id) => self.mouse.pane_drop = self.pane_drop_at(id, pos),
        }
    }

    /// Tell herdr where the active workspace or tab went, so the order holds
    /// when gerdr starts again.
    pub fn reorder_herdr(&mut self, what: Reorderable) {
        let Some(ws) = self.workspaces.get(self.active_workspace) else {
            return;
        };
        let Some(herdr) = self.session.herdr.as_mut() else {
            return;
        };
        let moved = match what {
            // A dropped pane tells herdr itself (see `pane_moves`).
            Reorderable::Pane(_) => return,
            Reorderable::Workspace => {
                let Some(id) = ws.herdr_id() else { return };
                let before = self.workspaces[self.active_workspace + 1..]
                    .iter()
                    .find_map(Workspace::herdr_id);
                herdr.workspace_move(id, before)
            }
            Reorderable::Tab => {
                let Some((workspace_id, id)) = ws
                    .herdr_id()
                    .zip(ws.tabs.get(ws.active_tab).and_then(Tab::herdr_tab_id))
                else {
                    return;
                };
                let before = ws.tabs[ws.active_tab + 1..]
                    .iter()
                    .find_map(Tab::herdr_tab_id);
                herdr.tab_move(workspace_id, id, before)
            }
        };
        if let Err(err) = moved {
            tracing::warn!("herdr: {err}");
        }
    }

    pub fn workspace(&self) -> Option<&Workspace> {
        self.workspaces.get(self.active_workspace)
    }

    /// The shown tab.
    pub fn tab(&self) -> Option<&Tab> {
        self.workspace().and_then(|ws| ws.tabs.get(ws.active_tab))
    }

    fn new_pane_id(&mut self) -> u32 {
        self.next_pane += 1;
        self.next_pane
    }

    /// Start a child on our socket, in its own process group; what it
    /// writes to its stderr goes to `app`'s log (see `panes::launch::log_file`).
    fn spawn(&mut self, cmd: Command, dir: &Path, app: &str) -> Option<u32> {
        let display = self.socket_name.clone();
        self.x11.ensure(&display);
        let x_display = self.x11.display().map(OsStr::to_owned);
        let pid = self.spawn_on(cmd, dir, app, &display, x_display.as_deref())?;
        self.procs.groups.push(pid as i32);
        Some(pid)
    }

    /// Start a child as `spawn` does, but on the Wayland display `display`
    /// of a project's server (see `keep`), and in a process group gerdr
    /// doesn't end: it keeps running when gerdr quits.
    pub fn spawn_kept(
        &mut self,
        cmd: Command,
        dir: &Path,
        app: &str,
        display: &str,
    ) -> Option<u32> {
        // No X display: its windows would go when gerdr does.
        self.spawn_on(cmd, dir, app, std::ffi::OsStr::new(display), None)
    }

    /// Start a child on Wayland display `display`, and X display `x_display`
    /// if any, in its own process group; reaped, but not ended by gerdr. The
    /// host's X display it never gets: its windows would open outside gerdr.
    fn spawn_on(
        &mut self,
        mut cmd: Command,
        dir: &Path,
        app: &str,
        display: &std::ffi::OsStr,
        x_display: Option<&std::ffi::OsStr>,
    ) -> Option<u32> {
        let socket = self
            .session
            .herdr
            .as_ref()
            .map(|h| h.socket().to_path_buf());
        panes::herdr::scrub_env(&mut cmd, socket.as_deref());
        match x_display {
            Some(x_display) => cmd.env("DISPLAY", x_display),
            None => cmd.env_remove("DISPLAY"),
        };
        cmd.env("WAYLAND_DISPLAY", display)
            .current_dir(dir)
            .process_group(0);
        if let Some(log) = panes::launch::log_file(app) {
            cmd.stderr(Stdio::from(log));
        }
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                self.procs.children.push(child);
                Some(pid)
            }
            Err(err) => {
                let program = cmd.get_program().to_string_lossy().into_owned();
                let why = match err.kind() {
                    std::io::ErrorKind::NotFound => {
                        format!("{program} isn't installed or not on PATH")
                    }
                    _ => format!("{program} didn't start: {err}"),
                };
                self.report_problem("spawn", why);
                None
            }
        }
    }

    /// Start a terminal for workspace `w`: a new herdr pane shown in
    /// Alacritty, or a plain Alacritty without herdr. The pane splits `split`
    /// off tab `t`'s focused terminal, or opens a herdr tab (or workspace)
    /// when there is none.
    fn start_terminal(
        &mut self,
        w: usize,
        t: Option<usize>,
        split: Dir,
    ) -> Option<(u32, Option<panes::herdr::PaneInfo>)> {
        self.start_terminal_running(w, t, split, None)
    }

    /// `start_terminal`, its shell starting in `run`'s folder, running
    /// `run`'s command if any.
    fn start_terminal_running(
        &mut self,
        w: usize,
        t: Option<usize>,
        split: Dir,
        run: Option<(PathBuf, Option<String>)>,
    ) -> Option<(u32, Option<panes::herdr::PaneInfo>)> {
        let dir = match &run {
            Some((cd, _)) => cd.clone(),
            None => self.workspaces[w].dir.clone(),
        };
        let pane = self.new_herdr_pane(w, t, split, run.clone());
        let pid = match &pane {
            Some(pane) => self.attach(pane, &dir),
            None => {
                let mut term = Command::new("alacritty");
                term.arg("--working-directory")
                    .arg(&dir)
                    .args(self.terminal_options());
                if let Some((_, Some(command))) = &run {
                    term.args(["-e", "sh", "-c", command]);
                }
                self.spawn(term, &dir, "alacritty")
            }
        };
        if pid.is_none()
            && let Some((herdr, pane)) = self.session.herdr.as_mut().zip(pane.as_ref())
        {
            let _ = herdr.pane_close(&pane.pane_id);
        }
        Some((pid?, pane))
    }

    /// A new herdr pane in `cwd` for workspace `w`: split off `target`, or
    /// in a new herdr tab, or workspace if `w` has none yet. `None` without
    /// herdr.
    fn open_herdr_pane(
        &mut self,
        w: usize,
        target: Option<String>,
        split: Dir,
        cwd: &Path,
    ) -> Option<Result<panes::herdr::PaneInfo, String>> {
        let env = self
            .session
            .herdr
            .as_ref()?
            .pane_env(&self.socket_name, self.x11.display());
        let ws = &self.workspaces[w];
        let workspace_id = ws.herdr_id().map(str::to_owned);
        let (dir, name, kind) = (ws.dir.clone(), ws.name.clone(), ws.kind);
        let record = ws.record.clone();
        let new_workspace = target.is_none() && workspace_id.is_none();
        let herdr = self.session.herdr.as_mut()?;
        let pane = match (target, workspace_id) {
            (Some(target), _) => herdr.pane_split(&target, split, cwd, &env),
            (None, Some(workspace_id)) => herdr.tab_create(&workspace_id, cwd, &env),
            (None, None) => {
                herdr.workspace_create(&dir, &name, kind == WorkspaceKind::Project, &env)
            }
        };
        if new_workspace && let Ok(pane) = &pane {
            self.mirror_herdr(&record, &pane.workspace_id);
        }
        Some(pane)
    }

    fn new_herdr_pane(
        &mut self,
        w: usize,
        t: Option<usize>,
        split: Dir,
        run: Option<(PathBuf, Option<String>)>,
    ) -> Option<panes::herdr::PaneInfo> {
        let ws = &self.workspaces[w];
        let target = t
            .and_then(|t| ws.tabs.get(t)?.herdr_split_target())
            .map(|p| p.pane_id.clone());
        let dir = ws.dir.clone();
        let pane = match self.open_herdr_pane(w, target, split, &dir)? {
            Ok(pane) => pane,
            Err(err) => {
                // It goes on as a plain terminal, which won't persist.
                self.show_warning(format!(
                    "herdr didn't open a terminal ({err}): this one won't persist"
                ));
                return None;
            }
        };
        let socket = self.session.herdr.as_ref()?.socket().to_path_buf();
        // The new shell gets the workspace's venv.
        let venv = self
            .herdr_record(&pane.workspace_id)
            .map(|r| r.venv.clone())
            .unwrap_or_default();
        let opened_in = pane.cwd.clone().unwrap_or_else(|| dir.clone());
        let prep = panes::prepare::Prep::new_pane(pane.pane_id.clone(), opened_in, dir, venv, run);
        panes::prepare::spawn_prepare(socket, vec![prep]);
        Some(pane)
    }

    /// The shown project's record of herdr workspace `herdr_id`.
    fn herdr_record(&self, herdr_id: &str) -> Option<&WorkspaceRecord> {
        let project = self.projects.project(self.project.as_deref()?)?;
        project.herdr_record(herdr_id)
    }

    /// The shown project's record `id`.
    fn record(&self, id: &str) -> Option<&WorkspaceRecord> {
        let project = self.projects.project(self.project.as_deref()?)?;
        project.workspaces.iter().find(|r| r.id == id)
    }

    /// The shown project's record of herdr pane `pane`.
    fn pane_record(&self, pane: &panes::herdr::PaneInfo) -> Option<&PaneRecord> {
        let record = self.herdr_record(&pane.workspace_id)?;
        record.panes.iter().find(|r| r.pane_id == pane.pane_id)
    }

    /// A new workspace of `kind` in `dir`, with a record of it in the shown
    /// project, for it to come back after a restart whatever it holds.
    fn new_workspace(&mut self, dir: PathBuf, kind: WorkspaceKind) -> Workspace {
        let mut ws = Workspace::new(dir, kind);
        ws.record = self.remember_workspace(&ws.name, kind, &ws.dir, None);
        ws
    }

    /// Add a workspace to the shown project's records, mirroring herdr
    /// workspace `herdr_id` if given (the one there already is, if any):
    /// the record's id; empty without a project.
    fn remember_workspace(
        &mut self,
        label: &str,
        kind: WorkspaceKind,
        dir: &Path,
        herdr_id: Option<&str>,
    ) -> String {
        let Some(project) = self
            .project
            .clone()
            .and_then(|id| self.projects.project_mut(&id))
        else {
            return String::new();
        };
        if let Some(record) = herdr_id.and_then(|id| project.herdr_record(id)) {
            return record.id.clone();
        }
        let id = project.new_workspace_id();
        project.workspaces.push(WorkspaceRecord {
            id: id.clone(),
            herdr_id: herdr_id.map(str::to_owned),
            label: label.to_owned(),
            kind: kind.to_record(),
            dir: dir.to_path_buf(),
            venv: Default::default(),
            tabs: Vec::new(),
            panes: Vec::new(),
            folded: None,
            side: None,
            restart_choices: Vec::new(),
        });
        self.projects.save();
        id
    }

    /// Forget the shown project's record `id`.
    fn forget_workspace(&mut self, id: &str) {
        if let Some(project) = self
            .project
            .clone()
            .and_then(|p| self.projects.project_mut(&p))
        {
            let before = project.workspaces.len();
            project.workspaces.retain(|r| r.id != id);
            if project.workspaces.len() != before {
                self.projects.save();
            }
        }
    }

    /// Record `id` of the shown project mirrors herdr workspace
    /// `herdr_id` from now on.
    fn mirror_herdr(&mut self, id: &str, herdr_id: &str) {
        let Some(project) = self.project.clone() else {
            return;
        };
        if let Some(record) = self.projects.record_mut(&project, id)
            && !record.mirrors(herdr_id)
        {
            record.herdr_id = Some(herdr_id.to_owned());
            self.projects.save();
        }
    }

    /// Show herdr pane `pane` in an Alacritty window.
    fn attach(&mut self, pane: &panes::herdr::PaneInfo, dir: &Path) -> Option<u32> {
        let dir = pane
            .cwd
            .as_deref()
            .filter(|d| d.is_dir())
            .unwrap_or(dir)
            .to_path_buf();
        let options = self.terminal_options();
        let term = panes::herdr::attach_command(&pane.terminal_id, &dir, &options);
        self.spawn(term, &dir, "alacritty")
    }

    /// Connect to herdr session `session` (starting it if needed), show what
    /// it already holds and follow its changes. Without herdr, terminals are
    /// plain Alacritty windows. A restarted server brings its workspaces back
    /// by itself, as fresh shells: what ran in them is run again. A fresh
    /// one has none.
    fn connect_herdr(&mut self, session: &str) {
        // Read before a server starting may save over it.
        let saved = panes::herdr::saved_workspace_count(session);
        let (mut herdr, start) = match panes::herdr::Herdr::connect_or_start(
            session,
            &self.socket_name,
            self.x11.display(),
        ) {
            Ok(connected) => connected,
            Err(err) => {
                return self.report_problem("herdr", format!("{err}: terminals won't persist"));
            }
        };
        problems::clear("herdr");
        let mut workspaces = herdr.workspace_list().unwrap_or_default();
        // A restarted server answers before it has brought back all it
        // saved. Those that come later are shown and run again as they come
        // (see `capture_commands`).
        if start == panes::herdr::Start::Restored {
            let deadline = Instant::now() + RESTORE_WAIT;
            while workspaces.len() < saved && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(100));
                if let Ok(list) = herdr.workspace_list() {
                    workspaces = list;
                }
            }
        }
        let subscribed = herdr.subscribe();
        let socket = herdr.socket().to_path_buf();
        self.session.herdr = Some(herdr);
        self.listen_live(&socket);
        // Let go of the workspaces closed while gerdr wasn't looking: their
        // apps come back without them (see `restore_saved`). An empty
        // list may be a server still restoring: keep them then, unless it
        // had nothing saved to restore (its new workspaces would take the
        // ids of the old ones). A restarted one must have brought back all
        // it saved.
        let complete = match start {
            panes::herdr::Start::Fresh => true,
            panes::herdr::Start::Attached => !workspaces.is_empty(),
            panes::herdr::Start::Restored => workspaces.len() >= saved,
        };
        if complete
            && let Some(project) = self
                .project
                .clone()
                .and_then(|id| self.projects.project_mut(&id))
        {
            let mut changed = false;
            for record in &mut project.workspaces {
                if let Some(id) = &record.herdr_id
                    && workspaces.iter().all(|ws| ws.workspace_id != *id)
                {
                    record.herdr_id = None;
                    changed = true;
                }
            }
            if changed {
                self.projects.save();
            }
        }
        if complete
            && let Some(id) = self.project.clone()
            && self.order_pending.remove(&id)
            && let (Some(herdr), Some(project)) =
                (self.session.herdr.as_mut(), self.projects.project(&id))
        {
            for problem in projects::reload::apply_order(herdr, project) {
                tracing::warn!("project file order: {problem}");
            }
            if let Ok(list) = herdr.workspace_list() {
                workspaces = list;
            }
        }
        for ws in &workspaces {
            self.sync_herdr_workspace(&ws.workspace_id);
        }
        self.restore_saved(false);
        if start == panes::herdr::Start::Restored {
            self.session.restored_at = Some(Instant::now());
            self.session.replay_pending = self
                .project
                .as_deref()
                .and_then(|id| self.projects.project(id))
                .map_or_else(HashSet::new, |p| {
                    p.workspaces
                        .iter()
                        .filter_map(|r| r.herdr_id.clone())
                        .filter(|id| workspaces.iter().all(|ws| ws.workspace_id != *id))
                        .collect()
                });
            self.replay(&workspaces);
        }
        self.refresh_agents();
        // The events' source goes last: it removes itself when the server goes.
        let tabs = self.watch_herdr_tabs(socket.clone());
        self.session.sources.extend(tabs);
        if let Some(project) = self.project.clone() {
            let fresh = start != panes::herdr::Start::Attached;
            self.watch_project_services(&project, socket, fresh);
        }
        let sub = match subscribed {
            Ok(sub) => sub,
            Err(err) => {
                return tracing::warn!(
                    "herdr events: {err}; changes made outside gerdr won't show"
                );
            }
        };
        let source = Generic::new(
            sub,
            Interest::READ,
            smithay::reexports::calloop::Mode::Level,
        );
        let inserted = self.loop_handle.insert_source(source, |_, sub, state| {
            // Safety: the subscription is never dropped while the loop runs.
            match unsafe { sub.get_mut() }.read() {
                Ok(events) => events
                    .into_iter()
                    .for_each(|event| state.on_herdr_event(event)),
                Err(()) => {
                    state.report_problem(
                        "herdr",
                        "herdr's server went away: new terminals won't persist".into(),
                    );
                    state.session.herdr = None;
                    state.session.poke = None;
                    state.session.agents.clear();
                    state.notify_agents();
                    state.session.tabs.clear();
                    state.services_server_gone();
                    // Closed as it went down: they come back with it.
                    state.session.closed_workspaces.clear();
                    // This source is the last one and removes itself.
                    state.session.sources.pop();
                    for token in std::mem::take(&mut state.session.sources) {
                        state.loop_handle.remove(token);
                    }
                    return Ok(PostAction::Remove);
                }
            }
            Ok(PostAction::Continue)
        });
        match inserted {
            Ok(token) => self.session.sources.push(token),
            Err(err) => tracing::warn!("herdr events: {err}"),
        }
    }

    /// Run again what ran in the panes of `workspaces`, just restored by a
    /// server restart, each in its venv; the panes without a command just
    /// get their venv. A pane is found in the records by its id, else by its
    /// place in the workspace.
    fn replay(&mut self, workspaces: &[panes::herdr::WorkspaceInfo]) {
        let Some(herdr) = self.session.herdr.as_mut() else {
            return;
        };
        let socket = herdr.socket().to_path_buf();
        let project = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id));
        let mut preps = Vec::new();
        for ws in workspaces {
            let order = herdr.tab_list(&ws.workspace_id).unwrap_or_default();
            let panes = herdr.pane_list(&ws.workspace_id).unwrap_or_default();
            let live: HashSet<&str> = panes.iter().map(|p| p.pane_id.as_str()).collect();
            let record = project.and_then(|p| p.herdr_record(&ws.workspace_id));
            for pane in &panes {
                let tab = order.iter().position(|t| *t == pane.tab_id).unwrap_or(0);
                let index = panes
                    .iter()
                    .filter(|p| p.tab_id == pane.tab_id)
                    .position(|p| p.pane_id == pane.pane_id)
                    .unwrap_or(0);
                let ws_dir = record
                    .map(|r| r.dir.clone())
                    .or_else(|| ws.dir())
                    .or_else(|| pane.cwd.clone())
                    .unwrap_or_default();
                let found = record
                    .and_then(|r| find_pane_record(&r.panes, &pane.pane_id, tab, index, &live));
                preps.push(panes::prepare::Prep {
                    pane_id: pane.pane_id.clone(),
                    pane_cwd: pane.cwd.clone().unwrap_or_else(|| ws_dir.clone()),
                    ws_dir,
                    venv: record.map(|r| r.venv.clone()).unwrap_or_default(),
                    // A sandbox's env means nothing in a pane outside it.
                    captured_env: found
                        .filter(|r| !r.in_sandbox())
                        .map(|r| r.env.clone())
                        .unwrap_or_default(),
                    cd: found.and_then(|r| r.cwd.clone()),
                    command: found.and_then(|r| r.restart_command()).map(str::to_owned),
                });
            }
        }
        // What runs again is a service, should it crash before it has run
        // long (see `Gerdr::restart_commands`).
        let now = Instant::now();
        for prep in &preps {
            if let Some(command) = &prep.command {
                let captured = projects::Captured {
                    command: command.clone(),
                    cwd: Some(prep.cd.clone().unwrap_or_else(|| prep.pane_cwd.clone())),
                    env: prep.captured_env.clone(),
                };
                let service = panes::control::Remembered::service(captured, now);
                self.session
                    .last_commands
                    .insert(prep.pane_id.clone(), service);
            }
        }
        panes::prepare::spawn_prepare(socket, preps);
    }

    fn on_herdr_event(&mut self, event: panes::herdr::Event) {
        tracing::debug!("herdr event {event:?}");
        let agents_changed = matches!(
            event,
            panes::herdr::Event::AgentsChanged | panes::herdr::Event::PaneGone { .. }
        );
        match event {
            panes::herdr::Event::AgentsChanged => {}
            panes::herdr::Event::Created { workspace_id } => {
                self.sync_herdr_workspace(&workspace_id)
            }
            // Its window closes by itself when the attach ends.
            panes::herdr::Event::PaneGone { pane_id } => {
                self.forget_service_pane(&pane_id);
                self.forget_herdr_pane(&pane_id);
            }
            panes::herdr::Event::PaneMoved {
                previous_pane_id,
                pane,
            } => {
                // herdr keeps the pane's id on a move. One gerdr moved
                // itself (see `pane_moves`) shows in its new tab already.
                let shown = self
                    .workspaces
                    .iter()
                    .flat_map(|ws| &ws.tabs)
                    .flat_map(Tab::herdr_panes)
                    .any(|p| p.pane_id == pane.pane_id && p.tab_id == pane.tab_id);
                if shown {
                    return;
                }
                // Shown elsewhere now: close the old window, then show the
                // pane where it went.
                for (window, pid) in self.forget_herdr_pane(&previous_pane_id) {
                    match window {
                        Some(window) => {
                            if let Some(toplevel) = window.toplevel() {
                                toplevel.send_close();
                            }
                        }
                        None => {
                            sys::process::kill_pid(pid, libc::SIGTERM);
                        }
                    }
                }
                self.sync_herdr_workspace(&pane.workspace_id);
            }
            // Forgotten if it stays closed (see `capture_commands`).
            panes::herdr::Event::WorkspaceClosed { workspace_id } => {
                self.session
                    .closed_workspaces
                    .entry(workspace_id)
                    .or_insert_with(Instant::now);
            }
            panes::herdr::Event::WorkspaceRenamed {
                workspace_id,
                label,
            } => {
                if let Some(project) = self.project.clone()
                    && let Some(record) = self.projects.herdr_record_mut(&project, &workspace_id)
                    && record.label != label
                {
                    record.label = label.clone();
                    self.projects.save();
                }
                if let Some(ws) = self
                    .workspaces
                    .iter_mut()
                    .find(|ws| ws.herdr_id() == Some(workspace_id.as_str()))
                {
                    ws.name = label;
                }
            }
        }
        if agents_changed {
            self.session.poke_herdr();
        }
    }

    /// Run again what ran in the workspaces `ids` that a restarted server
    /// brought back late.
    fn replay_late(&mut self, ids: Vec<String>) {
        let Some(herdr) = self.session.herdr.as_mut() else {
            return;
        };
        let workspaces: Vec<_> = ids
            .iter()
            .filter_map(|id| herdr.workspace_get(id).ok())
            .collect();
        for ws in &workspaces {
            self.session.replay_pending.remove(&ws.workspace_id);
        }
        if !workspaces.is_empty() {
            self.replay(&workspaces);
        }
    }

    /// Follow what herdr reports about the tabs and agents, polled off the
    /// event loop, and remember what runs in the panes. Returns the event
    /// loop source.
    fn watch_herdr_tabs(&mut self, socket: PathBuf) -> Option<RegistrationToken> {
        let (tx, rx): (_, Channel<panes::herdr::Round>) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            // Rounds are dropped once the server is gone.
            if let channel::Event::Msg(round) = event
                && state.session.herdr.is_some()
            {
                state.session.tabs = round.tabs;
                state.capture_commands();
                state.feed_services();
                state.track_tests();
                for id in state.projects.take_conflicts() {
                    let name = state
                        .projects
                        .project(&id)
                        .map_or(id.clone(), |p| p.name.clone());
                    state.toast_with(
                        format!("{name}'s project file edited; saves paused"),
                        Level::Warning,
                        Some(("Reload".into(), MenuAction::ReloadProjects)),
                    );
                }
                if let Some(agents) = round.agents {
                    state.session.agents = agents;
                    state.mark_agent_statuses();
                    state.notify_agents();
                    state.stage_agents_tick();
                    state.chats_refresh();
                }
            }
        });
        match inserted {
            Ok(token) => {
                // The thread stops once the source is removed.
                let poke = panes::herdr::watch_tabs(socket, AGENT_INTERVAL, move |round| {
                    tx.send(round).is_ok()
                });
                self.session.poke = Some(poke);
                Some(token)
            }
            Err(err) => {
                tracing::warn!("herdr tabs: {err}");
                None
            }
        }
    }

    /// Remember what runs in each pane of the shown project, to run it again
    /// after a server restart, and the layout of its tabs. A command is
    /// forgotten once its shell has been idle (or its pane gone) for
    /// `FORGET_IDLE`, a workspace once it has been closed that long. A round
    /// with no tabs at all says nothing: the server may be on its way down.
    /// Nothing is forgotten while the server is being restored, and the
    /// workspaces it brings back late have their commands run again.
    fn capture_commands(&mut self) {
        if self.session.tabs.is_empty() {
            return;
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        let restoring = self.session.restoring();
        if !restoring {
            self.session.replay_pending.clear();
        }
        let now = Instant::now();
        let mut changed = false;
        let mut live: HashSet<&str> = HashSet::new();
        let mut seen_workspaces: HashSet<&str> = HashSet::new();
        for detail in self.session.tabs.values() {
            for (index, pane) in detail.panes.iter().enumerate() {
                live.insert(&pane.pane_id);
                seen_workspaces.insert(&pane.workspace_id);
                // Without an answer about the process, nothing is known.
                let foreground = pane
                    .process
                    .as_ref()
                    .and_then(|info| projects::foreground_command(info, pane.cwd.as_deref()));
                panes::control::remember(
                    &mut self.session.last_commands,
                    &pane.pane_id,
                    foreground.as_ref(),
                    pane.cwd.as_deref(),
                    now,
                );
                let idle_long = match foreground {
                    Some(projects::Foreground::Idle) => {
                        let since = self
                            .session
                            .idle_since
                            .entry(pane.pane_id.clone())
                            .or_insert(now);
                        now - *since >= FORGET_IDLE && !restoring
                    }
                    _ => {
                        self.session.idle_since.remove(&pane.pane_id);
                        false
                    }
                };
                let leader = self.session.pane_leaders.get(&pane.pane_id).copied();
                let (mut note, leader) = leader_note(foreground, leader, idle_long);
                match leader {
                    Some(pid) => self.session.pane_leaders.insert(pane.pane_id.clone(), pid),
                    None => self.session.pane_leaders.remove(&pane.pane_id),
                };
                if restoring && note == Note::Clear {
                    note = Note::Keep;
                }
                if let Some(record) = self.projects.herdr_record_mut(&project, &pane.workspace_id) {
                    let place = (detail.index, index);
                    changed |= note_pane(&mut record.panes, &pane.pane_id, place, note);
                }
            }
        }
        self.session
            .pane_leaders
            .retain(|id, _| live.contains(id.as_str()));
        self.session
            .last_commands
            .retain(|id, _| live.contains(id.as_str()));
        let late: Vec<String> = self
            .session
            .replay_pending
            .iter()
            .filter(|id| seen_workspaces.contains(id.as_str()))
            .cloned()
            .collect();
        // Closed for a while, and not back.
        let closed: Vec<String> = self
            .session
            .closed_workspaces
            .iter()
            .filter(|(_, since)| now - **since >= FORGET_IDLE && !restoring)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &closed {
            self.session.closed_workspaces.remove(id);
        }
        let closed: HashSet<&str> = closed
            .iter()
            .map(String::as_str)
            .filter(|id| !seen_workspaces.contains(id))
            .collect();
        // A workspace still open in gerdr, with its apps, keeps its record.
        let open: HashSet<&str> = self
            .workspaces
            .iter()
            .map(|ws| ws.record.as_str())
            .collect();
        // Panes gone from a workspace still there.
        if let Some(p) = self.projects.project_mut(&project) {
            let before = p.workspaces.len();
            p.workspaces.retain(|r| {
                !r.herdr_id
                    .as_deref()
                    .is_some_and(|id| closed.contains(id) && !open.contains(r.id.as_str()))
            });
            changed |= p.workspaces.len() != before;
            for record in &mut p.workspaces {
                if record
                    .herdr_id
                    .as_deref()
                    .is_some_and(|id| closed.contains(id))
                {
                    record.herdr_id = None;
                    record.panes.clear();
                    changed = true;
                }
                let seen = record
                    .herdr_id
                    .as_deref()
                    .is_some_and(|id| seen_workspaces.contains(id));
                if !seen || restoring {
                    continue;
                }
                let before = record.panes.len();
                record.panes.retain(|r| {
                    if live.contains(r.pane_id.as_str()) {
                        return true;
                    }
                    let since = self
                        .session
                        .idle_since
                        .entry(r.pane_id.clone())
                        .or_insert(now);
                    now - *since < FORGET_IDLE
                });
                changed |= record.panes.len() != before;
            }
            let recorded: HashSet<&str> = p
                .workspaces
                .iter()
                .flat_map(|r| &r.panes)
                .map(|r| r.pane_id.as_str())
                .collect();
            self.session
                .idle_since
                .retain(|id, _| live.contains(id.as_str()) || recorded.contains(id.as_str()));
        }
        if changed {
            self.projects.save();
        }
        if !late.is_empty() {
            self.replay_late(late);
        }
    }

    /// Keep the shown project's records up to date with its workspaces,
    /// herdr or not, every `RECORDS_INTERVAL`.
    fn watch_records(&mut self) {
        let timer = Timer::from_duration(RECORDS_INTERVAL);
        let keep = |_, _: &mut (), state: &mut Gerdr| {
            state.keep_records();
            TimeoutAction::ToDuration(RECORDS_INTERVAL)
        };
        if let Err(err) = self.loop_handle.insert_source(timer, keep) {
            tracing::warn!("keeping workspace records: {err}");
        }
    }

    /// Remember the shown project's tab layouts once they settled and its
    /// workspaces' order; mirror the herdr workspaces they took on; forget
    /// a record without one once its workspace has been gone `FORGET_IDLE`,
    /// and any once its workspace closed on purpose is gone.
    fn keep_records(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let now = Instant::now();
        let mut changed = false;
        if self.changed_tabs().is_empty() {
            self.session.tabs_changed = None;
        } else if now - *self.session.tabs_changed.get_or_insert(now) >= TABS_SETTLE {
            changed |= self.record_tabs();
        }
        changed |= self.record_workspace_order();
        changed |= self.keep_nav(false);
        let mirrored: Vec<(String, String)> = self
            .workspaces
            .iter()
            .filter_map(|ws| Some((ws.record.clone(), ws.herdr_id()?.to_owned())))
            .collect();
        for (id, herdr_id) in mirrored {
            self.mirror_herdr(&id, &herdr_id);
        }
        let restoring = self.session.restoring();
        let open: HashSet<&str> = self
            .workspaces
            .iter()
            .map(|ws| ws.record.as_str())
            .collect();
        let closed: Vec<String> = self
            .session
            .closing_records
            .extract_if(|id| !open.contains(id.as_str()))
            .collect();
        if let Some(p) = self.projects.project_mut(&project)
            && !closed.is_empty()
        {
            p.workspaces.retain(|r| !closed.contains(&r.id));
            changed = true;
        }
        let gone: Vec<String> = self.projects.project(&project).map_or(Vec::new(), |p| {
            p.workspaces
                .iter()
                .filter(|r| r.herdr_id.is_none() && !open.contains(r.id.as_str()))
                .map(|r| r.id.clone())
                .collect()
        });
        self.session.gone_since.retain(|id, _| gone.contains(id));
        for id in gone {
            let since = *self.session.gone_since.entry(id.clone()).or_insert(now);
            if now - since >= FORGET_IDLE && !restoring {
                self.session.gone_since.remove(&id);
                if let Some(p) = self.projects.project_mut(&project) {
                    match p.workspaces.iter_mut().find(|r| r.id == id) {
                        // Its app quit: keep the place, not what to start.
                        Some(r) if r.keeps_place() => {
                            if !r.tabs.is_empty() || !r.panes.is_empty() {
                                r.tabs.clear();
                                r.panes.clear();
                                changed = true;
                            }
                        }
                        _ => {
                            p.workspaces.retain(|r| r.id != id);
                            changed = true;
                        }
                    }
                }
            }
        }
        if changed {
            self.projects.save();
            // Its tabs or workspaces changed, and so may its marks.
            if self.sides_home().is_some() {
                self.refresh_shared_marks();
            }
        }
        self.watch_shared_file();
        self.watch_clones();
        self.watch_home_clone();
    }

    /// The tab layouts of the shown project's workspaces that differ from
    /// what was saved of them, by record id.
    fn changed_tabs(&self) -> Vec<(String, Vec<TabRecord>)> {
        let mut changed = Vec::new();
        for ws in &self.workspaces {
            let Some(record) = self.record(&ws.record) else {
                continue;
            };
            let tabs: Vec<TabRecord> = ws.tabs.iter().filter_map(Tab::save).collect();
            if record.tabs != tabs {
                changed.push((record.id.clone(), tabs));
            }
        }
        changed
    }

    /// Remember the tab layouts of the shown project's workspaces; whether
    /// anything changed.
    fn record_tabs(&mut self) -> bool {
        self.session.tabs_changed = None;
        let changed = self.changed_tabs();
        let Some(project) = self.project.clone() else {
            return false;
        };
        let any = !changed.is_empty();
        for (id, tabs) in changed {
            if let Some(record) = self.projects.record_mut(&project, &id) {
                record.tabs = tabs;
            }
        }
        self.record_workspace_order() || any
    }

    /// Keep the shown project's workspaces in the sidebar's order, which
    /// herdr is told of but its project file isn't; whether it changed.
    fn record_workspace_order(&mut self) -> bool {
        let Some(project) = self.project.as_deref() else {
            return false;
        };
        let order: Vec<&str> = self
            .workspaces
            .iter()
            .map(|ws| ws.record.as_str())
            .collect();
        self.projects.order_workspaces(project, &order)
    }

    /// Read the Git status of the workspace folders now, then every
    /// `GIT_INTERVAL` those that could have changed (see `GitWatch::due`),
    /// off the event loop.
    fn watch_git(&mut self) {
        let (tx, rx): (_, Channel<state::GitRound>) = channel::channel();
        let read = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg((asked, git)) = event {
                // Folders no longer shown go; those not asked keep what they had.
                let dirs = state.git_dirs();
                let status = &mut state.git.status;
                status.retain(|dir, _| dirs.contains(dir) && !asked.contains(dir));
                status.extend(git.into_iter().map(|(dir, git)| (dir, Arc::new(git))));
                state.git.read_at.retain(|dir, _| dirs.contains(dir));
                state.git.pending = false;
                state.worktrees_read();
                state.repos_read();
                state.ci_roots_changed();
                if std::mem::take(&mut state.git.again) {
                    state.refresh_git();
                }
            }
        });
        self.git.read = Some(tx);
        let timer = self
            .loop_handle
            .insert_source(Timer::immediate(), move |_, _, state| {
                // A round can outlast the interval in a big repository.
                if !state.git.pending {
                    state.read_git(false);
                }
                TimeoutAction::ToDuration(GIT_INTERVAL)
            });
        if let Err(err) = read
            .map_err(|e| e.to_string())
            .and(timer.map_err(|e| e.to_string()))
        {
            tracing::warn!("git status: {err}");
        }
    }

    /// Read the Git status of all the workspace folders now, off the event
    /// loop; once the round under way is done, if there is one.
    pub fn refresh_git(&mut self) {
        if self.git.pending {
            self.git.again = true;
            return;
        }
        self.read_git(true);
    }

    /// Read the Git status of the workspace folders off the event loop:
    /// `all` of them, or those that could have changed.
    fn read_git(&mut self, all: bool) {
        let Some(tx) = self.git.read.clone() else {
            return;
        };
        let now = Instant::now();
        // What agents at work may be changing.
        let working = self
            .session
            .agents
            .iter()
            .filter(|a| a.agent_status == panes::herdr::AgentStatus::Working);
        for dir in working.filter_map(|a| a.foreground_cwd.as_ref().or(a.cwd.as_ref())) {
            self.git.busy_at.insert(dir.clone(), now);
        }
        // Older ones were read since, however long a round took.
        self.git
            .busy_at
            .retain(|_, at| now.duration_since(*at) < Duration::from_secs(60));
        let focused = self.notices.host_focused;
        let dirs: Vec<PathBuf> = (self.git_dirs().into_iter())
            .filter(|dir| all || self.git.due(dir, focused, now))
            .collect();
        if dirs.is_empty() {
            return;
        }
        for dir in &dirs {
            self.git.read_at.insert(dir.clone(), now);
        }
        self.git.pending = true;
        let asked = dirs.clone();
        git::read_all(dirs, move |git| {
            let _ = tx.send((asked, git));
        });
    }

    /// The folders whose Git status is read: the workspaces' and those the
    /// repositories panel lists, each once.
    fn git_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = (self.workspaces.iter().map(|ws| ws.dir.clone()))
            .chain(self.panel_dirs().into_iter().map(|d| d.dir))
            .collect();
        dirs.sort();
        dirs.dedup();
        dirs
    }

    /// Ask the browsers where the web pages' windows are now and every
    /// `WEB_INTERVAL`, off the event loop (see `web_pages`).
    fn watch_web_pages(&mut self) {
        let (tx, rx): (_, Channel<Vec<(panes::web_pages::WebPane, String)>>) = channel::channel();
        let read = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(found) = event {
                state.web.pending = false;
                state.take_web_urls(found);
            }
        });
        let timer = self
            .loop_handle
            .insert_source(Timer::immediate(), move |_, _, state| {
                if !state.web.pending {
                    let panes = state.web_panes();
                    if !panes.is_empty() {
                        state.web.pending = true;
                        let tx = tx.clone();
                        let instance = state.instance_dir.clone();
                        panes::web_pages::read_all(panes, instance, move |found| {
                            let _ = tx.send(found);
                        });
                    }
                }
                TimeoutAction::ToDuration(WEB_INTERVAL)
            });
        if let Err(err) = read
            .map_err(|e| e.to_string())
            .and(timer.map_err(|e| e.to_string()))
        {
            tracing::warn!("web pages: {err}");
        }
    }

    /// The panes showing a web page launched by its link, with their
    /// windows' titles, but those gerdr's extension follows (see
    /// `web_control`).
    fn web_panes(&self) -> Vec<panes::web_pages::WebPane> {
        let mut panes = Vec::new();
        for (w, ws) in self.workspaces.iter().enumerate() {
            for (t, tab) in ws.tabs.iter().enumerate() {
                for pane in &tab.panes {
                    let Some(command) = pane.app_command.as_deref() else {
                        continue;
                    };
                    if !is_web_link(command) || self.web.control.follows(pane.id) {
                        continue;
                    }
                    let Some(title) = window_title(&pane.window) else {
                        continue;
                    };
                    panes.push(panes::web_pages::WebPane {
                        workspace: w,
                        tab: t,
                        pane: pane.id,
                        command: command.to_owned(),
                        title,
                    });
                }
            }
        }
        panes
    }

    /// Take in where the web pages are now: each pane still showing the
    /// link it was asked about now has the page's URL as its command, for
    /// the tab layouts to save (see `record_tabs`) and a restart to open.
    fn take_web_urls(&mut self, found: Vec<(panes::web_pages::WebPane, String)>) {
        for (web, url) in found {
            let pane = self
                .workspaces
                .get_mut(web.workspace)
                .and_then(|ws| ws.tabs.get_mut(web.tab))
                .and_then(|tab| tab.panes.iter_mut().find(|p| p.id == web.pane));
            if let Some(pane) = pane
                && pane.app_command.as_deref() == Some(web.command.as_str())
            {
                tracing::debug!("web page {} now at {url}", web.command);
                pane.app_command = Some(url);
            }
        }
    }

    /// Ask herdr which agents run in the session now.
    fn refresh_agents(&mut self) {
        let Some(herdr) = self.session.herdr.as_mut() else {
            return;
        };
        match herdr.agent_list() {
            Ok(agents) => {
                self.session.agents = agents;
                self.mark_agent_statuses();
                self.notify_agents();
                self.stage_agents_tick();
                self.chats_refresh();
            }
            Err(err) => tracing::debug!("herdr: {err}"),
        }
    }

    /// Notify of each agent that just came to need input or finished where
    /// the user can't see it: in a hidden tab, or anywhere while gerdr's
    /// window is in the background (see `agents::agent_news`). herdr's own
    /// idea of what the user has seen follows its focused pane, not
    /// gerdr's, so a finished agent may come back `idle` rather than
    /// `done`: both count.
    fn notify_agents(&mut self) {
        let mut watched: Vec<agents::Watched> = self
            .session
            .agents
            .iter()
            .map(|agent| {
                let place = self.herdr_pane_place(&agent.pane_id);
                let mut body: Vec<&str> = place
                    .map(|(w, _)| self.workspaces[w].name.as_str())
                    .into_iter()
                    .collect();
                body.extend(
                    agent
                        .title
                        .as_deref()
                        .map(str::trim)
                        .filter(|t| !t.is_empty()),
                );
                agents::Watched {
                    key: agents::AgentKey::Herdr(agent.pane_id.clone()),
                    status: agent.agent_status,
                    label: agent.label().to_owned(),
                    body: body.join(" · "),
                    seen: self.notices.host_focused
                        && place.is_some_and(|(w, t)| self.is_visible(w, t)),
                    finished: None,
                }
            })
            .collect();
        watched.extend(self.cursor_watched());
        watched.extend(self.test_watched());
        // Away from the machine, nothing is in sight.
        if self.away() {
            watched.iter_mut().for_each(|a| a.seen = false);
        }
        let news = agents::agent_news(
            &self.session.agent_statuses,
            &watched,
            &mut self.session.blocked_since,
            Instant::now(),
            BLOCKED_REMINDER,
        );
        let now = Instant::now();
        let since = watched
            .iter()
            .map(|a| {
                let at = match self.agent_since.get(&a.key) {
                    Some((status, at)) if *status == a.status => *at,
                    _ => now,
                };
                (a.key.clone(), (a.status, at))
            })
            .collect();
        self.agent_since = since;
        self.session.agent_statuses = watched.into_iter().map(|a| (a.key, a.status)).collect();
        self.mark_seen_agents();
        // One sound a round, however many changed: needing input first.
        if let Some(news) = news.iter().max_by_key(|n| n.blocked) {
            sys::sound::play(&self.settings.sounds, news.blocked);
        }
        if let Some(notifier) = self
            .notices
            .notifier
            .as_mut()
            .filter(|_| self.settings.notify)
        {
            for news in news.iter().filter(|n| !n.seen) {
                notifier.send(&news.key.to_string(), &news.summary, &news.body);
            }
        }
        for news in news {
            let url = match &news.key {
                agents::AgentKey::Herdr(pane) => format!("/#/go/{pane}"),
                _ => "/".to_owned(),
            };
            let tag = news.key.to_string();
            let note = phone::web_push::Note {
                title: news.summary,
                body: news.body,
                tag,
                url,
            };
            self.push_phone(note, news.reminder);
        }
    }

    /// Follow what look the system prefers (see `system_theme`), for
    /// `ThemeMode::System`, from `first`, the reading started at start if
    /// it wasn't waited for.
    fn watch_system_theme(&mut self, first: Option<sys::system_theme::Reading>) {
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(dark) = event {
                state.system_theme_changed(dark);
            }
        });
        match inserted {
            Ok(_) => sys::system_theme::watch(first, move |dark| {
                let _ = tx.send(dark);
            }),
            Err(err) => tracing::warn!("system theme: {err}"),
        }
    }

    /// Show and focus gerdr's window on the host, with `token` from the
    /// notification daemon if it sent one (see `activate`).
    fn raise_window(&mut self, token: Option<&str>) {
        if token.is_none() && sys::activate::niri_focus() {
            return;
        }
        if self.notices.activation.is_none() {
            self.notices.activation = sys::activate::Activation::new(self.backend.window());
        }
        match self.notices.activation.as_mut() {
            Some(activation) => activation.activate(token),
            None => self.backend.window().focus_window(),
        }
    }

    /// Connect to the host's notification daemon, and show the agent of
    /// each notification the user clicks.
    fn connect_notifier(&mut self) {
        let notifier = match sys::notify::Notifier::connect(config::load_notifications()) {
            Ok(notifier) => notifier,
            Err(err) => return tracing::warn!("notifications: {err}"),
        };
        let fd = match notifier.fd() {
            Ok(fd) => fd,
            Err(err) => return tracing::warn!("notifications: {err}"),
        };
        let source = Generic::new(fd, Interest::READ, smithay::reexports::calloop::Mode::Level);
        let inserted = self.loop_handle.insert_source(source, |_, _, state| {
            let Some(notifier) = state.notices.notifier.as_mut() else {
                return Ok(PostAction::Remove);
            };
            match notifier.dispatch() {
                Ok(clicked) => {
                    for click in clicked {
                        if let Some(key) = click.key.strip_prefix(projects::services::NOTIFY_PREFIX)
                        {
                            state.service_notification_clicked(key);
                        } else {
                            state.focus_agent(&agents::AgentKey::parse(&click.key));
                        }
                        state.raise_window(click.token.as_deref());
                    }
                    Ok(PostAction::Continue)
                }
                Err(()) => {
                    tracing::warn!("session bus went away; no more notifications");
                    state.notices.notifier = None;
                    Ok(PostAction::Remove)
                }
            }
        });
        match inserted {
            Ok(_) => self.notices.notifier = Some(notifier),
            Err(err) => tracing::warn!("notifications: {err}"),
        }
    }

    /// The workspace and tab herdr pane `pane_id` is in.
    pub(crate) fn herdr_pane_place(&self, pane_id: &str) -> Option<(usize, usize)> {
        self.workspaces.iter().enumerate().find_map(|(w, ws)| {
            Some((
                w,
                ws.tabs
                    .iter()
                    .position(|t| t.herdr_panes().any(|p| p.pane_id == pane_id))?,
            ))
        })
    }

    /// Tell herdr the agents the user looks at are seen, turning `done` into
    /// `idle`: gerdr in front and the agent's tab shown. herdr counts only
    /// what its own client shows, so an agent that finished in sight stayed
    /// `done`. Once while it stays `done`, so herdr isn't asked every round.
    fn mark_seen_agents(&mut self) {
        use panes::herdr::AgentStatus::Done;
        let done: Vec<&panes::herdr::AgentInfo> = (self.session.agents.iter())
            .filter(|a| a.agent_status == Done)
            .collect();
        self.session
            .seen_sent
            .retain(|pane| done.iter().any(|a| a.pane_id == *pane));
        if !self.notices.host_focused {
            return;
        }
        let in_sight: Vec<String> = done
            .iter()
            .filter(|a| !self.session.seen_sent.contains(&a.pane_id))
            .filter(|a| {
                self.herdr_pane_place(&a.pane_id)
                    .is_some_and(|(w, t)| self.is_visible(w, t))
            })
            .map(|a| a.pane_id.clone())
            .collect();
        let Some(herdr) = self.session.herdr.as_mut() else {
            return;
        };
        for pane in in_sight {
            if let Err(err) = herdr.agent_focus(&pane) {
                tracing::warn!("herdr: marking {pane} seen: {err}");
            }
            self.session.seen_sent.insert(pane);
        }
    }

    /// Show agent `key`: herdr's in its pane, a Cursor chat in Cursor.
    pub fn focus_agent(&mut self, key: &agents::AgentKey) {
        match key {
            agents::AgentKey::Herdr(pane_id) => self.focus_herdr_agent(pane_id),
            agents::AgentKey::Cursor(chat) => self.focus_cursor_chat(chat),
            agents::AgentKey::Ci(link) => self.open_ci_link(link.clone()),
            agents::AgentKey::Test(pane_id) => {
                self.focus_test_run(pane_id);
            }
        }
    }

    /// Show the pane agent card `pane_id` stands for: switch to its workspace
    /// and tab and focus its window. herdr counts the agent as seen then.
    fn focus_herdr_agent(&mut self, pane_id: &str) {
        if machines::work::split_pane(pane_id).is_some() {
            self.show_machine_pane(pane_id);
            return;
        }
        if !self.show_herdr_pane(pane_id) {
            return;
        }
        if let Some(herdr) = self.session.herdr.as_mut()
            && let Err(err) = herdr.agent_focus(pane_id)
        {
            tracing::debug!("herdr: {err}");
        }
        self.session.poke_herdr();
    }

    /// Switch to the workspace and tab of herdr pane `pane_id` and focus its
    /// window; false if no window shows it.
    pub(crate) fn show_herdr_pane(&mut self, pane_id: &str) -> bool {
        let shows = |p: &Pane| p.herdr.as_ref().is_some_and(|h| h.pane_id == pane_id);
        let found = self.workspaces.iter().enumerate().find_map(|(w, ws)| {
            ws.tabs.iter().enumerate().find_map(|(t, tab)| {
                Some((w, t, tab.panes.iter().find(|p| shows(p))?.window.clone()))
            })
        });
        let Some((w, t, window)) = found else {
            // Its window isn't up yet: it takes focus in its tab as it maps.
            let Some((w, t)) = self.herdr_pane_place(pane_id) else {
                return false;
            };
            self.active_workspace = w;
            self.workspaces[w].active_tab = t;
            self.show_active();
            return true;
        };
        self.active_workspace = w;
        let ws = &mut self.workspaces[w];
        ws.active_tab = t;
        ws.tabs[t].focused = Some(window);
        self.show_active();
        true
    }

    /// Close herdr pane `pane_id` and what shows it; its tab goes too if
    /// that was all it held.
    pub(crate) fn close_herdr_pane(&mut self, pane_id: &str) {
        if machines::work::split_pane(pane_id).is_some() {
            return self.close_machine_pane(pane_id);
        }
        let is_it =
            |h: &Option<panes::herdr::PaneInfo>| h.as_ref().is_some_and(|p| p.pane_id == pane_id);
        let mut panes = Vec::new();
        for tab in self.workspaces.iter().flat_map(|ws| &ws.tabs) {
            let shown = tab.panes.iter().filter(|p| is_it(&p.herdr));
            panes.extend(shown.map(|p| (Some(p.window.clone()), p.herdr.clone())));
            let starting = tab.expected.iter().filter(|e| is_it(&e.herdr));
            panes.extend(starting.map(|e| (None, e.herdr.clone())));
        }
        if panes.is_empty() {
            // Nothing shows it: herdr alone has it.
            if let Some(herdr) = self.session.herdr.as_mut()
                && let Err(err) = herdr.pane_close(pane_id)
            {
                tracing::warn!("herdr: {err}");
            }
            return;
        }
        self.close_panes(panes);
    }

    /// The agent rows of each workspace, in sidebar order. Those of the
    /// other workspaces that ask something, or test runs that failed, also
    /// show in the "Needs you" list, unless the config hides it or the inbox has them
    /// dismissed or snoozed.
    pub fn agent_views(&self) -> Vec<Vec<AgentView>> {
        let now = crate::sys::clock::now_secs();
        self.workspaces
            .iter()
            .enumerate()
            .map(|(w, ws)| {
                let mut views = self.session.herdr_cards(ws);
                for view in &mut views {
                    let paused = match &view.key {
                        agents::AgentKey::Herdr(pane) => self.pane_paused(pane),
                        _ => false,
                    };
                    view.paused = paused;
                    // A stage agent at a milestone stop or blocked is idle
                    // to herdr, but its turn is the user's.
                    if let agents::AgentKey::Herdr(pane) = &view.key
                        && !paused
                        && view.status != panes::herdr::AgentStatus::Blocked
                        && self.stage_turn_at(pane)
                    {
                        view.status = panes::herdr::AgentStatus::Blocked;
                        view.turn = true;
                    }
                }
                views.extend(self.cursor_cards(w));
                views.extend(self.test_cards(ws));
                if self.settings.needs_you && w != self.active_workspace {
                    for view in &mut views {
                        // Only what is the user's turn, as the inbox counts.
                        let yours = view.status == panes::herdr::AgentStatus::Blocked
                            || view.test == Some(crate::github::ci::CiState::Failed);
                        view.inbox = yours && !self.inbox_hides_agent(view, now);
                    }
                }
                views
            })
            .collect()
    }

    /// Unlink herdr pane `pane_id` from what shows it; returns its window, or
    /// the pid of the terminal still starting for it.
    fn forget_herdr_pane(&mut self, pane_id: &str) -> Vec<(Option<Window>, u32)> {
        let mut found = Vec::new();
        let mut dropped = false;
        let is_it =
            |h: &Option<panes::herdr::PaneInfo>| h.as_ref().is_some_and(|p| p.pane_id == pane_id);
        for tab in self.workspaces.iter_mut().flat_map(|ws| &mut ws.tabs) {
            for pane in tab.panes.iter_mut().filter(|p| is_it(&p.herdr)) {
                pane.herdr = None;
                pane.chat = None;
                found.push((Some(pane.window.clone()), 0));
            }
            for e in tab.expected.iter_mut().filter(|e| is_it(&e.herdr)) {
                e.herdr = None;
                e.chat = None;
                found.extend(e.pid.map(|pid| (None, pid)));
            }
            // A parked one has nothing left to attach: its leaf goes.
            let gone = |e: &Expected| e.parked && e.herdr.is_none();
            for e in tab.expected.extract_if(.., |e| gone(e)) {
                panes::layout::remove(&mut tab.layout, e.pane);
                dropped = true;
            }
        }
        if dropped {
            self.prune();
            self.arrange();
        }
        found
    }

    /// Show the panes of herdr workspace `workspace_id` that gerdr doesn't
    /// show yet: in the tab mirroring theirs, else in a new tab. A new tab
    /// holding just the panes a saved tab held is rebuilt as saved, with its
    /// Zed and apps; any other is laid out like herdr's, with the apps saved
    /// for it to the right. A new workspace takes its kind and folder from
    /// the project's record, else from what gerdr told herdr, and its active
    /// tab from herdr.
    fn sync_herdr_workspace(&mut self, workspace_id: &str) {
        let known: HashSet<String> = self
            .workspaces
            .iter()
            .flat_map(|ws| &ws.tabs)
            .flat_map(Tab::herdr_panes)
            .map(|p| p.pane_id.clone())
            .collect();
        let Some(herdr) = self.session.herdr.as_mut() else {
            return;
        };
        // Events replay when the subscription opens: what they name may be gone.
        let Ok(panes) = herdr.pane_list(workspace_id) else {
            return;
        };
        let panes: Vec<_> = panes
            .into_iter()
            .filter(|p| !known.contains(&p.pane_id))
            .collect();
        if panes.is_empty() {
            return;
        }
        // Or the one whose record it is, back after its panes went.
        let mirroring = self
            .project
            .as_deref()
            .and_then(|p| self.projects.project(p)?.herdr_record(workspace_id))
            .map(|r| r.id.as_str());
        let existing = self.workspaces.iter().position(|ws| {
            ws.herdr_id() == Some(workspace_id) || Some(ws.record.as_str()) == mirroring
        });
        let info = match existing {
            Some(_) => None,
            None => match herdr.workspace_get(workspace_id) {
                Ok(info) => Some(info),
                Err(_) => return,
            },
        };
        // The new panes by tab, in herdr's tab order, with herdr's layout for new tabs.
        let order = herdr.tabs(workspace_id).unwrap_or_default();
        let focused_tab = order.iter().find(|t| t.focused).map(|t| t.tab_id.clone());
        let mut tabs: Vec<(
            String,
            Vec<panes::herdr::PaneInfo>,
            Vec<panes::herdr::LayoutPane>,
        )> = Vec::new();
        for tab_id in order.into_iter().map(|t| t.tab_id) {
            let in_tab: Vec<_> = panes
                .iter()
                .filter(|p| p.tab_id == tab_id)
                .cloned()
                .collect();
            if in_tab.is_empty() {
                continue;
            }
            let mirrored = existing.is_some_and(|w| {
                self.workspaces[w]
                    .tabs
                    .iter()
                    .any(|t| t.herdr_tab_id() == Some(&tab_id))
            });
            let cells = if mirrored {
                Vec::new()
            } else {
                herdr.pane_layout(&in_tab[0].pane_id).unwrap_or_default()
            };
            tabs.push((tab_id, in_tab, cells));
        }

        let record = self.herdr_record(workspace_id).cloned();
        let saved = record.as_ref().map_or(Vec::new(), |r| r.tabs.clone());
        let w = match existing {
            Some(w) => w,
            None => {
                let info = info.expect("asked of herdr when no workspace shows it");
                let (dir, kind, id) = match &record {
                    Some(record) => (
                        record.dir.clone(),
                        WorkspaceKind::from_record(record.kind),
                        record.id.clone(),
                    ),
                    None => {
                        let dir = info
                            .dir()
                            .or_else(|| panes[0].cwd.clone())
                            .or_else(home_dir)
                            .unwrap_or_default();
                        let kind = if info.is_project() {
                            WorkspaceKind::Project
                        } else {
                            WorkspaceKind::Terminal
                        };
                        let id =
                            self.remember_workspace(&info.label, kind, &dir, Some(workspace_id));
                        (dir, kind, id)
                    }
                };
                let mut ws = Workspace::new(dir, kind);
                ws.name = info.label;
                ws.record = id;
                self.insert_workspace(ws)
            }
        };
        let dir = self.workspaces[w].dir.clone();
        let area = self.content_rect();
        // Whether a tab came back as saved: it brings its own Zed, if any.
        let mut restored_any = false;
        let mut zed_expected = false;
        for (tab_id, in_tab, cells) in tabs {
            let mirrored = self.workspaces[w]
                .tabs
                .iter()
                .position(|t| t.herdr_tab_id() == Some(&tab_id));
            let live: HashSet<&str> = in_tab.iter().map(|p| p.pane_id.as_str()).collect();
            let saved_tab = saved
                .iter()
                .find(|r| same_panes(&r.layout, &live))
                .filter(|_| mirrored.is_none());
            // Saved for this tab, but its panes changed since.
            let extra_apps: Vec<String> = match (mirrored, saved_tab) {
                (None, None) => saved
                    .iter()
                    .find(|r| r.herdr_tab.as_deref() == Some(tab_id.as_str()))
                    .map_or(Vec::new(), |r| {
                        saved_apps(&r.layout)
                            .into_iter()
                            .map(str::to_owned)
                            .collect()
                    }),
                _ => Vec::new(),
            };
            let mut started = Vec::new();
            for pane in in_tab {
                if let Some(pid) = self.attach(&pane, &dir) {
                    started.push((self.new_pane_id(), pid, pane));
                }
            }
            let mut restored = RestoredTab::default();
            let t = match mirrored {
                Some(t) => t,
                None => {
                    let layout = match saved_tab {
                        Some(saved_tab) => {
                            restored_any = true;
                            let ids = started
                                .iter()
                                .map(|(id, _, pane)| (pane.pane_id.clone(), *id))
                                .collect();
                            restored = restore_tab(&saved_tab.layout, &ids, &mut self.next_pane);
                            restored.layout.take()
                        }
                        None => {
                            let rects: Vec<_> = started
                                .iter()
                                .filter_map(|(id, _, pane)| {
                                    let c = cells.iter().find(|c| c.pane_id == pane.pane_id)?.rect;
                                    Some((
                                        *id,
                                        Rectangle::new(
                                            (c.x, c.y).into(),
                                            (c.width, c.height).into(),
                                        ),
                                    ))
                                })
                                .collect();
                            Node::from_rects(&rects)
                        }
                    };
                    let ws = &mut self.workspaces[w];
                    ws.tabs.push(Tab {
                        layout,
                        label: saved_tab.and_then(|r| r.label.clone()),
                        ..Default::default()
                    });
                    ws.tabs.len() - 1
                }
            };
            let tab = &mut self.workspaces[w].tabs[t];
            for (id, pid, pane) in started {
                if !tab
                    .layout
                    .as_ref()
                    .is_some_and(|l| l.leaves().contains(&id))
                {
                    tab.split(None, id, None, area);
                }
                let mut e = Expected::terminal(pid, id, false, Some(pane));
                // Followed once its tab shows (see `chats_sync`).
                if restored.chats.contains(&id) {
                    e.chat = Some(chat::PaneChat::opened());
                }
                tab.expected.push(e);
            }
            for command in extra_apps {
                let id = self.new_pane_id();
                self.workspaces[w].tabs[t].split(None, id, Some(Dir::Right), area);
                restored.apps.push((id, command));
            }
            zed_expected |= self.fill_restored(w, t, restored);
        }

        if existing.is_none() {
            let (restored, zed) = self.restore_app_tabs(w, &saved, false);
            restored_any |= restored;
            zed_expected |= zed;
            let ws = &mut self.workspaces[w];
            if let Some(t) = focused_tab
                .and_then(|id| ws.tabs.iter().position(|t| t.herdr_tab_id() == Some(&id)))
            {
                ws.active_tab = t;
            }
        }

        // A project gerdr opened gets its Zed back over the first tab,
        // unless its tabs came back as saved.
        let ws = &self.workspaces[w];
        if existing.is_none()
            && !restored_any
            && ws.kind == WorkspaceKind::Project
            && !ws.tabs.is_empty()
        {
            let zed = self.new_pane_id();
            let tab = &mut self.workspaces[w].tabs[0];
            let below = tab.layout.take().map(Box::new);
            tab.layout = Some(match below {
                Some(second) => Node::Split {
                    dir: Dir::Down,
                    ratio: TOP_RATIO,
                    first: Box::new(Node::Leaf(zed)),
                    second,
                },
                None => Node::Leaf(zed),
            });
            tab.expected.push(Expected::new(None, "zed", zed, true));
            zed_expected = true;
        }
        if zed_expected {
            self.launch_next_zed();
        }
        // Once the whole workspace is back: an app that didn't start left
        // its leaf, and maybe its tab, empty.
        self.prune();
        self.arrange();
    }

    /// Bring back the saved tabs of workspace `w` without terminals (Zed
    /// alone, apps) where they were; with `all`, the others too, without
    /// their terminals. Whether any came back, and whether a Zed window was
    /// queued.
    fn restore_app_tabs(&mut self, w: usize, saved: &[TabRecord], all: bool) -> (bool, bool) {
        let mut restored_any = false;
        let mut zed_expected = false;
        for (i, saved_tab) in saved.iter().enumerate() {
            if !all && !saved_tab.layout.herdr_panes().is_empty() {
                continue;
            }
            // A feature's file's tab, on its file.
            if let Some(doc) = saved_tab.doc {
                let tabs = &self.workspaces[w].tabs;
                let first = usize::from(tabs.first().is_some_and(Tab::is_feature));
                restored_any |= self.restore_doc_tab(w, doc, i + first);
                continue;
            }
            let mut restored = restore_tab(&saved_tab.layout, &HashMap::new(), &mut self.next_pane);
            let Some(layout) = restored.layout.take() else {
                continue;
            };
            restored_any = true;
            let ws = &mut self.workspaces[w];
            // A feature's panel tab, first, isn't saved: the rest go after it.
            let first = usize::from(ws.tabs.first().is_some_and(Tab::is_feature));
            let t = (i + first).min(ws.tabs.len());
            ws.tabs.insert(
                t,
                Tab {
                    layout: Some(layout),
                    label: saved_tab.label.clone(),
                    ..Default::default()
                },
            );
            zed_expected |= self.fill_restored(w, t, restored);
        }
        (restored_any, zed_expected)
    }

    /// Bring back the shown project's workspaces herdr won't: those its
    /// records keep without a herdr workspace (all of them, if `all`: herdr
    /// isn't there), with their Zed and apps, minus their terminals, in
    /// their place in the records' order. One with nothing else to bring
    /// back is forgotten.
    fn restore_saved(&mut self, all: bool) {
        let Some(records) = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id))
        else {
            return;
        };
        let records: Vec<WorkspaceRecord> = records
            .workspaces
            .iter()
            .filter(|r| all || r.herdr_id.is_none())
            .filter(|r| self.workspaces.iter().all(|ws| ws.record != r.id))
            .cloned()
            .collect();
        let mut zed_expected = false;
        for record in records {
            // A feature's workspace comes back with only its panel tab.
            let feature = (self.project.as_ref()).is_some_and(|id| {
                let own = self.features.all.get(id).map_or(&[][..], Vec::as_slice);
                features::workspace::feature_on(own, &record.dir).is_some()
                    || features::workspace::feature_on(self.viewed_of(id), &record.dir).is_some()
            });
            if !feature && !record.tabs.iter().any(|t| t.layout.holds_apps()) {
                if record.herdr_id.is_none() && !record.keeps_place() {
                    self.forget_workspace(&record.id);
                }
                continue;
            }
            let mut ws =
                Workspace::new(record.dir.clone(), WorkspaceKind::from_record(record.kind));
            if !record.label.is_empty() {
                ws.name = record.label.clone();
            }
            ws.record = record.id.clone();
            let w = self.insert_workspace(ws);
            zed_expected |= self.restore_app_tabs(w, &record.tabs, true).1;
        }
        if zed_expected {
            self.launch_next_zed();
        }
        self.prune();
        self.arrange();
    }

    /// Add `ws` in its record's place in the shown project's order (last
    /// without one), keeping the active workspace; its index.
    fn insert_workspace(&mut self, ws: Workspace) -> usize {
        let order: Vec<&str> = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id))
            .map_or(Vec::new(), |p| {
                p.workspaces.iter().map(|r| r.id.as_str()).collect()
            });
        let place = |id: &str| order.iter().position(|o| *o == id).unwrap_or(usize::MAX);
        let mine = place(&ws.record);
        let w = self
            .workspaces
            .iter()
            .filter(|open| place(&open.record) <= mine)
            .count();
        if w <= self.active_workspace && w < self.workspaces.len() {
            self.active_workspace += 1;
        }
        self.workspaces.insert(w, ws);
        w
    }

    /// Fill the leaves `restored` kept in tab `t` of workspace `w`: queue
    /// its Zed windows and launch its apps. Whether a Zed window was queued.
    fn fill_restored(&mut self, w: usize, t: usize, restored: RestoredTab) -> bool {
        let tab = &mut self.workspaces[w].tabs[t];
        for &zed in &restored.zed {
            tab.expected.push(Expected::new(None, "zed", zed, true));
        }
        for (id, command) in restored.apps {
            self.launch_into(w, t, Some(id), &command);
        }
        // Only an app still running brings back its other windows; their
        // leaves wait for them, the others go (the caller prunes).
        for (id, command, title) in restored.windows {
            let pid = self.keep.kept_pid(&command);
            let tab = &mut self.workspaces[w].tabs[t];
            match pid {
                Some(pid) => {
                    let mut expected = Expected::new(Some(pid), "", id, false);
                    expected.kept = true;
                    expected.window_of = Some((command, title));
                    tab.expected.push(expected);
                }
                None => {
                    panes::layout::remove(&mut tab.layout, id);
                }
            }
        }
        !restored.zed.is_empty()
    }

    /// Open `dir` as a project workspace (Zed on top, a terminal below) and
    /// show it. A folder already open as a project is just switched to.
    pub fn open_project(&mut self, dir: PathBuf) {
        let dir = dir.canonicalize().unwrap_or(dir);
        if let Some(idx) = self
            .workspaces
            .iter()
            .position(|ws| ws.kind == WorkspaceKind::Project && ws.dir == dir)
        {
            self.switch_workspace(idx);
            return;
        }

        nav::switcher::remember(&dir);
        self.launcher
            .frecency
            .touch(&format!("folder:{}", dir.display()));
        self.launcher.frecency.save();
        let zed = self.new_pane_id();
        let mut tab = Tab {
            layout: Some(Node::Leaf(zed)),
            ..Default::default()
        };
        tab.expected.push(Expected::new(None, "zed", zed, true));
        let mut ws = self.new_workspace(dir, WorkspaceKind::Project);
        ws.tabs.push(tab);
        self.workspaces.push(ws);
        let w = self.workspaces.len() - 1;
        if let Some((pid, herdr)) = self.start_terminal(w, Some(0), Dir::Down) {
            let term = self.new_pane_id();
            let tab = &mut self.workspaces[w].tabs[0];
            tab.layout
                .as_mut()
                .expect("a Zed tab starts with its Zed's leaf")
                .split(zed, term, Dir::Down, TOP_RATIO);
            tab.expected
                .push(Expected::terminal(pid, term, false, herdr));
        }

        self.switch_workspace(w);
        self.launch_next_zed();
        self.prune();
    }

    /// Open a new terminal workspace in `dir` (one full-height terminal) and show it.
    pub fn open_terminal(&mut self, dir: PathBuf) {
        let dir = dir.canonicalize().unwrap_or(dir);
        nav::switcher::remember(&dir);
        let ws = self.new_workspace(dir, WorkspaceKind::Terminal);
        self.workspaces.push(ws);
        let w = self.workspaces.len() - 1;
        let Some((pid, herdr)) = self.start_terminal(w, None, Dir::Right) else {
            if let Some(ws) = self.workspaces.pop() {
                self.forget_workspace(&ws.record);
            }
            return;
        };
        let id = self.new_pane_id();
        self.workspaces[w].tabs.push(Tab::terminal(pid, id, herdr));
        self.switch_workspace(w);
        self.prune();
    }

    /// Zed windows come from a shared editor process, so they can only be told
    /// apart by app_id. Start them one at a time: the next queued one once the
    /// previous window has shown up (or never will). A window restored with
    /// the project opens the workspace folder; one launched by command runs
    /// that command (with gerdr's data dir, see `panes::launch::own_instance`).
    /// Whether a window that didn't start left its leaf, for the caller to
    /// prune.
    fn launch_next_zed(&mut self) -> bool {
        if self.procs.old_zed_running() {
            return false; // reaping tries again
        }
        self.launch_next(panes::launch::ZED_APP_ID, |gerdr, w, t, i| {
            let dir = gerdr.workspaces[w].dir.clone();
            let mut command = gerdr.workspaces[w].tabs[t].expected[i].app_command.clone();
            if let Some(now) = command.as_deref().and_then(|c| gerdr.zed_on_now(c)) {
                gerdr.workspaces[w].tabs[t].expected[i].app_command = Some(now.clone());
                command = Some(now);
            }
            let pid = match command {
                Some(command) => gerdr.start_app(w, t, &command, None)?,
                None => {
                    // `-n`: a new Zed window, handed to the running editor if there is one.
                    let mut zed = Command::new("zed");
                    zed.arg("-n")
                        .arg("--user-data-dir")
                        .arg(&gerdr.zed_data)
                        .args(gerdr.zed_folders(&dir));
                    gerdr.spawn(zed, &dir, "zed")?
                }
            };
            gerdr.procs.zed.push(pid as i32);
            Some(pid)
        })
    }

    /// Start the first window queued under `app_id` (an expectation without
    /// a pid) with `start`, given its workspace, tab and place among the
    /// tab's expected, unless one is already on its way: such windows are
    /// told apart by app_id only, so they come one at a time. One that
    /// doesn't start is dropped with its leaf, and the next is tried:
    /// whether any was, for the caller to prune.
    fn launch_next(
        &mut self,
        app_id: &str,
        mut start: impl FnMut(&mut Self, usize, usize, usize) -> Option<u32>,
    ) -> bool {
        let mut dropped = false;
        loop {
            let mut queued = None;
            for (w, ws) in self.workspaces.iter().enumerate() {
                for (t, tab) in ws.tabs.iter().enumerate() {
                    for (i, e) in tab
                        .expected
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| e.app_id == app_id)
                    {
                        if e.pid.is_some() {
                            return dropped; // one is already on its way
                        }
                        if !e.is_stopped() {
                            queued.get_or_insert((w, t, i));
                        }
                    }
                }
            }
            let Some((w, t, i)) = queued else {
                return dropped;
            };
            // One keeping its logins in the keyring waits for it, and
            // the ones after it (see `keyring`).
            let e = &mut self.workspaces[w].tabs[t].expected[i];
            if e.app_command
                .as_deref()
                .is_some_and(panes::launch::uses_keyring)
                && !sys::keyring::state().ready()
            {
                e.held = true;
                self.wait_for_keyring();
                return dropped;
            }
            let pid = start(self, w, t, i);
            let tab = &mut self.workspaces[w].tabs[t];
            match pid {
                Some(pid) => {
                    let e = &mut tab.expected[i];
                    e.pid = Some(pid);
                    e.held = false;
                    // Its wait for a window starts now, not when queued.
                    e.started = Instant::now();
                    return dropped;
                }
                // A Zed keeps its leaf, for the layout, with a Retry.
                None if app_id == panes::launch::ZED_APP_ID => {
                    let e = &mut tab.expected[i];
                    e.timed_out = true;
                    let (pane, label) = (e.pane, e.label());
                    self.toast_not_started(pane, &label);
                }
                None => {
                    let gone = tab.expected.remove(i);
                    panes::layout::remove(&mut tab.layout, gone.pane);
                    dropped = true;
                }
            }
        }
    }

    /// Say `label`, for pane `pane`, didn't start, with a Retry: in a toast
    /// unless its pane shows, whose placeholder says it with the same buttons.
    fn toast_not_started(&mut self, pane: u32, label: &str) {
        let shown = (self.tab()).is_some_and(|tab| tab.expected.iter().any(|e| e.pane == pane));
        if shown {
            return;
        }
        self.toast_with(
            format!("{label} didn't start"),
            Level::Error,
            Some(("Retry".into(), MenuAction::RetryExpected(pane))),
        );
    }

    /// Ask the user for a folder (on the host) to open as a new workspace of `kind`.
    pub fn pick_workspace(&mut self, kind: WorkspaceKind) {
        let start = self
            .workspace()
            .and_then(|ws| ws.dir.parent())
            .map(Path::to_path_buf)
            .or_else(home_dir);
        let title = match kind {
            WorkspaceKind::Project => "Pick a folder to add to the project as a workspace",
            WorkspaceKind::Terminal | WorkspaceKind::Cursor => {
                "Pick a folder to open a terminal workspace in"
            }
        };
        self.pick_folder(title, start, PickFor::Workspace(kind));
    }

    /// Ask zenity for a folder for the project menu's form, starting in
    /// `start` (else the home folder).
    pub fn pick_folder_for_menu(&mut self, start: Option<PathBuf>) {
        let start = start.or_else(home_dir);
        self.pick_folder("Pick the project's folder", start, PickFor::MenuFolder);
    }

    /// Ask zenity for a folder (on the host) under `title`, starting in
    /// `start`; `poll_picker` hands the answer on as `purpose` says. One
    /// open for the same purpose already stays; one open for another gives
    /// way, so the folder picked goes where it was last asked for.
    fn pick_folder(&mut self, title: &str, start: Option<PathBuf>, purpose: PickFor) {
        self.pick(title, start, purpose, true);
    }

    /// Ask zenity for files to attach to an agent's chat, any number,
    /// starting in `start` (see `pick_folder`).
    pub(crate) fn pick_files(&mut self, start: Option<PathBuf>, purpose: PickFor) {
        self.pick("Pick files to attach", start, purpose, false);
    }

    /// Ask zenity for a folder, or for files (`folder` false).
    fn pick(&mut self, title: &str, start: Option<PathBuf>, purpose: PickFor, folder: bool) {
        match self.overlays.picker.take() {
            Some(open) if open.1 == purpose => return self.overlays.picker = Some(open),
            Some((mut other, _)) => {
                let _ = other.kill();
                let _ = other.wait();
            }
            None => {}
        }
        let mut cmd = Command::new("zenity");
        cmd.arg("--file-selection");
        match folder {
            true => cmd.arg("--directory"),
            false => cmd.args(["--multiple", "--separator=\n"]),
        };
        cmd.arg(format!("--title={title}"))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(start) = start {
            cmd.arg(format!("--filename={}/", start.display()));
        }
        match cmd.spawn() {
            Ok(child) => {
                problems::clear("zenity");
                self.overlays.picker = Some((child, purpose));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.report_problem(
                "zenity",
                match folder {
                    true => "Can't ask for a folder: zenity isn't installed (install it, or type the path)",
                    false => "Can't ask for files: zenity isn't installed (install it, or type @ in the reply)",
                }
                .into(),
            ),
            Err(err) => {
                let what = if folder { "folder" } else { "file" };
                self.report_problem(
                    "zenity",
                    format!("The {what} picker (zenity) didn't start: {err}"),
                )
            }
        }
    }

    fn poll_picker(&mut self) {
        let Some((picker, _)) = &mut self.overlays.picker else {
            return;
        };
        let status = match picker.try_wait() {
            Ok(None) => return,
            Ok(Some(status)) => status,
            Err(_) => {
                self.overlays.picker = None;
                return;
            }
        };
        // Already reaped by `try_wait` above.
        #[allow(clippy::zombie_processes)]
        let (mut picker, kind) = self.overlays.picker.take().expect("looked at above");
        let mut out = String::new();
        if let Some(stdout) = picker.stdout.as_mut() {
            let _ = stdout.read_to_string(&mut out);
        }
        let path = out.trim_end_matches('\n');
        if status.success() && !path.is_empty() {
            match kind {
                PickFor::Workspace(WorkspaceKind::Project) => {
                    self.open_project(PathBuf::from(path))
                }
                PickFor::Workspace(WorkspaceKind::Terminal) => {
                    self.open_terminal(PathBuf::from(path))
                }
                PickFor::Workspace(WorkspaceKind::Cursor) => self.open_cursor(None),
                PickFor::MenuFolder => {
                    // zenity gave back the folder for the form.
                    if let Some(menu) = self.overlays.project_menu.as_mut() {
                        menu.browsed(Path::new(&path));
                    }
                }
                PickFor::Venv { project, workspace } => {
                    self.set_venv(&project, &workspace, PathBuf::from(path))
                }
                PickFor::ChatFiles(pane_id) => {
                    let paths = path.lines().filter(|l| !l.is_empty()).map(PathBuf::from);
                    self.chat_attach(&pane_id, paths.collect())
                }
            }
        }
    }

    /// Close every pane of workspace `idx`; it goes away once their
    /// windows do. One where something runs asks first (see
    /// `Gerdr::ask_close_workspace`).
    pub fn close_workspace(&mut self, idx: usize) {
        let Some(ws) = self.workspaces.get(idx) else {
            return;
        };
        let running = self.workspace_running(idx);
        if running.is_empty() {
            // A feature's closes at once, nothing lost: saying so, with the
            // way back, as its card stays and only looks quieter.
            let feature = (self.workspace_feature(idx))
                .map(|f| (f.project.clone(), f.slug.clone(), f.title.clone()));
            self.close_workspace_now(idx);
            if let Some((project, slug, title)) = feature {
                let open = ("Open".to_owned(), MenuAction::OpenFeature(project, slug));
                let text = format!("Closed the workspace of \u{201c}{title}\u{201d}");
                self.toast_with(text, Level::Success, Some(open));
            }
            return;
        }
        let ids = ws
            .tabs
            .iter()
            .flat_map(|tab| &tab.panes)
            .map(|p| p.id)
            .collect();
        self.ask_close_workspace(idx, ids, &running);
    }

    /// Close workspace `idx` without asking.
    pub fn close_workspace_now(&mut self, idx: usize) {
        if let Some(ws) = self.workspaces.get(idx) {
            // Closed on purpose: once gone, it doesn't come back.
            self.session.closing_records.insert(ws.record.clone());
            let tabs: Vec<_> = ws.tabs.iter().map(Self::closing).collect();
            tabs.into_iter().for_each(|panes| self.close_panes(panes));
            for t in 0..self.workspaces[idx].tabs.len() {
                self.drop_unstarted(idx, t);
            }
            self.prune();
            self.arrange();
        }
    }

    /// Give up on the windows of tab `t` of workspace `w`, closing, that
    /// nothing was started for (a Zed's that didn't start, say): no window
    /// would come to close.
    fn drop_unstarted(&mut self, w: usize, t: usize) {
        let tab = &mut self.workspaces[w].tabs[t];
        let (gone, kept) = std::mem::take(&mut tab.expected)
            .into_iter()
            .partition(|e| e.pid.is_none() && e.herdr.is_none());
        tab.expected = kept;
        for e in gone {
            panes::layout::remove(&mut tab.layout, e.pane);
        }
    }

    /// What closing `tab` takes: each window with the herdr pane it shows,
    /// and the herdr panes whose windows haven't shown up yet.
    fn closing(tab: &Tab) -> Vec<(Option<Window>, Option<panes::herdr::PaneInfo>)> {
        let shown = tab
            .panes
            .iter()
            .map(|p| (Some(p.window.clone()), p.herdr.clone()));
        shown
            .chain(
                tab.expected
                    .iter()
                    .filter(|e| e.herdr.is_some())
                    .map(|e| (None, e.herdr.clone())),
            )
            .collect()
    }

    /// Close herdr panes in herdr, which ends their attached windows; ask
    /// other windows to close.
    fn close_panes(&mut self, panes: Vec<(Option<Window>, Option<panes::herdr::PaneInfo>)>) {
        for (window, pane) in panes {
            let closed = match (self.session.herdr.as_mut(), &pane) {
                (Some(herdr), Some(pane)) => herdr
                    .pane_close(&pane.pane_id)
                    .inspect_err(|err| tracing::warn!("herdr: {err}"))
                    .is_ok(),
                _ => false,
            };
            if closed && let Some(pane) = &pane {
                self.held_tab_closed(&pane.pane_id);
            }
            if let Some(window) = window {
                if !closed && let Some(toplevel) = window.toplevel() {
                    toplevel.send_close();
                }
                self.closing.push(window);
            }
        }
    }

    pub fn switch_workspace(&mut self, idx: usize) {
        if idx < self.workspaces.len() {
            self.active_workspace = idx;
            self.show_active();
        }
    }

    /// A new tab with a full-height terminal in the current workspace.
    pub fn new_tab(&mut self) {
        if self.workspace().is_none() {
            return;
        }
        let Some((pid, herdr)) = self.start_terminal(self.active_workspace, None, Dir::Right)
        else {
            return;
        };
        let id = self.new_pane_id();
        let ws = &mut self.workspaces[self.active_workspace];
        ws.tabs.push(Tab::terminal(pid, id, herdr));
        ws.active_tab = ws.tabs.len() - 1;
        self.show_active();
    }

    /// Open a tab in workspace `w` whose shell runs `command` in `cd`, and
    /// show it.
    pub fn new_tab_running(&mut self, w: usize, cd: &Path, command: String) {
        self.new_tab_in(w, cd, Some(command));
    }

    /// Open a tab in workspace `w` whose shell starts in `cd`, running
    /// `command` if any, and show it.
    pub fn new_tab_in(&mut self, w: usize, cd: &Path, command: Option<String>) {
        self.new_tab_pane(w, cd, command);
    }

    /// `new_tab_in`, saying which herdr pane the tab's terminal is, when
    /// herdr says.
    pub fn new_tab_pane(&mut self, w: usize, cd: &Path, command: Option<String>) -> Option<String> {
        if w >= self.workspaces.len() {
            return None;
        }
        if w != self.active_workspace {
            self.switch_workspace(w);
        }
        let run = Some((cd.to_path_buf(), command));
        let (pid, herdr) = self.start_terminal_running(w, None, Dir::Right, run)?;
        let pane = herdr.as_ref().map(|h| h.pane_id.clone());
        let id = self.new_pane_id();
        let ws = &mut self.workspaces[w];
        ws.tabs.push(Tab::terminal(pid, id, herdr));
        ws.active_tab = ws.tabs.len() - 1;
        self.show_active();
        pane
    }

    /// Open a tab at the end of workspace `w` whose shell starts in `cd`
    /// running `command`, and leave what shows as it is. Its herdr pane, when
    /// herdr says.
    pub fn new_tab_pane_behind(&mut self, w: usize, cd: &Path, command: String) -> Option<String> {
        if w >= self.workspaces.len() {
            return None;
        }
        let run = Some((cd.to_path_buf(), Some(command)));
        let (pid, herdr) = self.start_terminal_running(w, None, Dir::Right, run)?;
        let pane = herdr.as_ref().map(|h| h.pane_id.clone());
        let id = self.new_pane_id();
        self.workspaces[w].tabs.push(Tab::terminal(pid, id, herdr));
        self.arrange();
        pane
    }

    /// Open a tab in workspace `w` laid out like a project's first: Zed on
    /// `dir` on top, a terminal in `dir` below, and show it. The Zed is
    /// launched by command, so the tab brings it back on `dir` when restored.
    pub fn new_project_tab(&mut self, w: usize, dir: &Path) {
        let command = self.zed_on(dir);
        let Some((t, zed)) = self.push_zed_tab(w, command) else {
            return;
        };
        let run = Some((dir.to_path_buf(), None));
        if let Some((pid, herdr)) = self.start_terminal_running(w, Some(t), Dir::Down, run) {
            let term = self.new_pane_id();
            let tab = &mut self.workspaces[w].tabs[t];
            tab.layout
                .as_mut()
                .expect("a Zed tab starts with its Zed's leaf")
                .split(zed, term, Dir::Down, TOP_RATIO);
            tab.expected
                .push(Expected::terminal(pid, term, false, herdr));
        }
        self.launch_next_zed();
        self.prune();
        self.show_active();
    }

    /// The command of a project tab's Zed on `dir`: `zed -n` on the folders
    /// `zed_folders` has for it.
    fn zed_on(&self, dir: &Path) -> String {
        let quote = |p: &PathBuf| crate::panes::desktop::shell_quote(&p.to_string_lossy());
        let folders: Vec<String> = self.zed_folders(dir).iter().map(quote).collect();
        format!("zed -n {}", folders.join(" "))
    }

    /// `command` as `zed_on` has it now, when it is a `zed -n <folder>` that
    /// a project tab saved before Zed opened a feature's repositories: Zed
    /// greys out all of a feature folder opened alone.
    fn zed_on_now(&self, command: &str) -> Option<String> {
        zed_n_folder(command).map(|dir| self.zed_on(dir))
    }

    /// Open a tab in workspace `w` with a Zed alone, launched by `command`
    /// (`zed -n <folder> …`, which brings it back when restored), and show
    /// it.
    pub fn new_zed_tab(&mut self, w: usize, command: String) {
        if self.push_zed_tab(w, command).is_none() {
            return;
        }
        self.launch_next_zed();
        self.prune();
        self.show_active();
    }

    /// A new tab in workspace `w`, active, waiting for a Zed launched by
    /// `command`: the tab's index and the Zed's pane id.
    fn push_zed_tab(&mut self, w: usize, command: String) -> Option<(usize, u32)> {
        if w >= self.workspaces.len() {
            return None;
        }
        if w != self.active_workspace {
            self.switch_workspace(w);
        }
        let zed = self.new_pane_id();
        let mut tab = Tab {
            layout: Some(Node::Leaf(zed)),
            ..Default::default()
        };
        let mut expected = Expected::new(None, panes::launch::ZED_APP_ID, zed, true);
        expected.app_command = Some(command);
        tab.expected.push(expected);
        let ws = &mut self.workspaces[w];
        ws.tabs.push(tab);
        let t = ws.tabs.len() - 1;
        ws.active_tab = t;
        Some((t, zed))
    }

    /// Split the focused pane like herdr: it keeps the left or top half, a
    /// new terminal in the workspace folder gets the other and the focus.
    pub fn split_pane(&mut self, dir: Dir) {
        let Some(ws) = self.workspace() else { return };
        if ws.tabs.is_empty() {
            return;
        }
        // The feature panel's tab has nothing to split: a tab of its own.
        if !ws.tabs[ws.active_tab].takes_panes() {
            return self.new_tab();
        }
        let (w, t) = (self.active_workspace, ws.active_tab);
        let Some((pid, herdr)) = self.start_terminal(w, Some(t), dir) else {
            return;
        };
        let (id, area) = (self.new_pane_id(), self.content_rect());
        let tab = &mut self.workspaces[w].tabs[t];
        tab.split(None, id, Some(dir), area);
        tab.expected.push(Expected::terminal(pid, id, true, herdr));
        self.arrange();
    }

    /// Close the focused pane; its space goes to its sibling once its window is gone.
    /// One where something runs asks first (see `Gerdr::ask_close_pane`).
    pub fn close_pane(&mut self) {
        let Some(id) = self.tab().and_then(Tab::focused_id) else {
            return;
        };
        match self.running_in_pane(id) {
            Some(what) => self.ask_close_pane(id, what),
            None => self.close_pane_now(id),
        }
    }

    /// Close pane `id` of the active tab without asking.
    pub fn close_pane_now(&mut self, id: u32) {
        let Some(pane) = self
            .tab()
            .and_then(|tab| tab.panes.iter().find(|p| p.id == id))
        else {
            return;
        };
        self.close_panes(vec![(Some(pane.window.clone()), pane.herdr.clone())]);
    }

    /// Close every pane in the tab; the tab goes away once their windows do.
    /// One where something runs asks first (see `Gerdr::ask_close_tab`).
    pub fn close_tab(&mut self, idx: usize) {
        let Some(tab) = self.workspace().and_then(|ws| ws.tabs.get(idx)) else {
            return;
        };
        if !tab.closes() {
            return self.refuse_pinned_close();
        }
        // A draft isn't saved: it is for the user to save or drop.
        if tab
            .review()
            .is_some_and(|review| review.wd.diff.editing.is_some())
        {
            return self.show_warning(git::worktrees::diff::DRAFT_OPEN.into());
        }
        let running: Vec<String> = tab
            .panes
            .iter()
            .filter_map(|p| self.running_in(p))
            .collect();
        if running.is_empty() {
            return self.close_tab_now(idx);
        }
        let panes = tab.panes.iter().map(|p| p.id).collect();
        self.ask_close_tab(idx, panes, &running);
    }

    /// Close tab `idx` of the active workspace without asking.
    pub fn close_tab_now(&mut self, idx: usize) {
        self.close_tab_in(self.active_workspace, idx);
    }

    /// Close tab `idx` of workspace `w` without asking.
    pub(crate) fn close_tab_in(&mut self, w: usize, idx: usize) {
        if let Some(tab) = self.workspaces.get(w).and_then(|ws| ws.tabs.get(idx))
            && tab.closes()
        {
            self.close_panes(Self::closing(tab));
            self.doc_tab_closing(w, idx);
            self.drop_unstarted(w, idx);
            self.prune();
            self.arrange();
        }
    }

    pub fn switch_tab(&mut self, idx: usize) {
        if let Some(ws) = self.workspaces.get_mut(self.active_workspace)
            && idx < ws.tabs.len()
        {
            ws.active_tab = idx;
            self.show_active();
        }
    }

    /// Where the tab `id` is: its workspace and its place there.
    pub fn tab_place(&self, id: u64) -> Option<(usize, usize)> {
        tab_place(&self.workspaces, id)
    }

    /// The help as the panel shows it now: the keys that don't work over
    /// what has the keys (a panel, the welcome screen, a dialog) greyed
    /// out. A menu open closes on the key, so what is under it decides.
    fn shown_help(&self) -> Arc<Help> {
        let over = self.open_overlays().find(|o| {
            matches!(
                o.facts().keys,
                overlay::Keys::All | overlay::Keys::WithPrefix
            )
        });
        let Some(over) = over else {
            return self.ui.keys.keymap.help();
        };
        Arc::new(self.ui.keys.keymap.help_at(keys::Reach {
            works: &|action| prefix_works(over, action),
            to_app: false,
        }))
    }

    /// What `pos` is over in the help panel, while it shows.
    pub fn help_hit(&self, pos: Point<f64, Logical>) -> Option<HelpHit> {
        if !(self.ui.keys.prefix_armed || self.hover.help_pinned) {
            return None;
        }
        self.chrome.drawn().help.as_ref()?.hit(pos)
    }

    /// A click at `pos` on what `press` says in the help panel: as its
    /// key after the prefix. A pinned panel stays open for the next. What
    /// is under the pointer is found again, as the panel may be gone or
    /// covered.
    pub fn help_press(&mut self, press: HelpPress, pos: Point<f64, Logical>) {
        self.ui.keys.prefix_armed = false;
        match press {
            HelpPress::Action(action) => self.run_action(action),
            HelpPress::Close => self.hover.help_pinned = false,
            HelpPress::NotHere => {}
        }
        let time = self.start_time.elapsed().as_millis() as u32;
        self.pointer_moved(pos, time);
    }

    pub fn run_action(&mut self, action: Action) {
        let tabs = self.workspace().map_or(0, |ws| ws.tabs.len());
        let tab = self.workspace().map_or(0, |ws| ws.active_tab);
        let (wss, ws) = (self.workspaces.len(), self.active_workspace);
        // Without a project, there is nothing to act on yet.
        let anywhere = matches!(
            action,
            Action::Projects
                | Action::ToggleTheme
                | Action::Shortcuts
                | Action::ReloadProjects
                | Action::Quit
        );
        if self.project.is_none() && !anywhere {
            return;
        }
        match action {
            Action::NewTab => self.new_tab(),
            Action::NewAgent => self.open_agent_picker(self.active_workspace),
            Action::PauseAgents => self.toggle_agents_paused(),
            Action::Zoom(step) => self.step_zoom(step),
            Action::TextSize(step) => self.step_text_size(step),
            Action::CloseTab => self.close_tab(tab),
            Action::RenameTab if tabs > 0 => self.start_rename(RenameTarget::Tab(ws, tab)),
            Action::MoveTab(step) => self.move_tab(step),
            Action::NextTab if tabs > 0 => self.switch_tab((tab + 1) % tabs),
            Action::PrevTab if tabs > 0 => self.switch_tab((tab + tabs - 1) % tabs),
            Action::GotoTab(idx) => self.switch_tab(idx),
            Action::NewProject => self.pick_workspace(WorkspaceKind::Project),
            Action::NewTerminal => self.open_terminal(home_dir().unwrap_or_default()),
            Action::CloseWorkspace => self.close_workspace(ws),
            Action::NextWorkspace if wss > 0 => self.switch_workspace((ws + 1) % wss),
            Action::PrevWorkspace if wss > 0 => self.switch_workspace((ws + wss - 1) % wss),
            Action::WorkspaceMenu => self.open_workspace_menu(),
            Action::PaneMenu => self.open_pane_menu(),
            Action::Split(dir) => self.split_pane(dir),
            Action::ClosePane => self.close_pane(),
            Action::SendPrompt => self.send_focused_prompt(),
            Action::FocusSide(side) => {
                let area = self.content_rect();
                self.focus_pane(|tab| {
                    // By the layout under a zoom: moving on ends it.
                    let from = tab.focused_id()?;
                    panes::layout::neighbor(&tab.shown_layout_rects(area), from, side, &tab.recent)
                });
            }
            Action::ToggleTheme => self.toggle_theme(),
            Action::ReloadProjects => self.reload_projects(),
            Action::Shortcuts => self.hover.help_pinned = !self.hover.help_pinned,
            Action::Switcher => self.open_switcher(),
            Action::Run => self.open_run_prompt(panes::launch::Place::Split),
            Action::RunTab => self.open_run_prompt(panes::launch::Place::Tab),
            Action::Projects if self.project.is_some() => self.toggle_project_menu(),
            Action::Projects => self.open_welcome(true),
            Action::LastProject => self.switch_to_last_project(),
            Action::GoBack => self.go_back(),
            Action::GoForward => self.go_forward(),
            Action::ToggleRestart => self.toggle_restart(),
            Action::ToggleVenv => self.toggle_venv(),
            Action::PickVenv => self.pick_venv(),
            Action::RunStartCommands => {
                if let Some(id) = self.project.clone() {
                    self.run_start_commands(&id);
                }
            }
            Action::RestartPane => self.restart_focused_pane(),
            Action::StopPane => self.stop_focused_pane(),
            Action::MovePane(side) => {
                if let Some(id) = self.tab().and_then(Tab::focused_id) {
                    self.move_pane(id, side);
                }
            }
            Action::SwapPane(side) => {
                if let Some(id) = self.tab().and_then(Tab::focused_id) {
                    self.swap_pane(id, side);
                }
            }
            Action::FlipPane => {
                if let Some(id) = self.tab().and_then(Tab::focused_id) {
                    self.flip_pane(id);
                }
            }
            Action::ZoomPane => {
                if let Some(id) = self.tab().and_then(Tab::focused_id) {
                    self.zoom_pane(id);
                }
            }
            Action::PaneToNewTab => {
                if let Some(id) = self.tab().and_then(Tab::focused_id) {
                    self.move_pane_to_tab(id, None);
                }
            }
            // Their key closes them again, as the inbox's does.
            Action::Worktrees if self.is_open(Overlay::Worktrees) => {
                self.apply_worktrees(git::worktrees::Outcome::Close)
            }
            Action::Worktrees => self.open_worktrees(None),
            Action::Repos if self.is_open(Overlay::Repos) => {
                self.apply_repos(git::repos::Outcome::Close)
            }
            Action::Repos => self.open_repos(),
            Action::Inbox if self.is_open(Overlay::Inbox) => self.close_inbox(),
            Action::Inbox => self.open_inbox(None),
            Action::Tasks if self.is_open(Overlay::Tasks) => self.close_tasks(),
            Action::Tasks => self.open_tasks(0),
            Action::Machines if self.is_open(Overlay::Machines) => self.close_machines(),
            Action::Machines => self.open_machines(None),
            Action::Features => self.open_features(),
            Action::Scrollback if self.is_open(Overlay::Scrollback) => self.close_scrollback(),
            Action::Scrollback => self.open_focused_scrollback(),
            Action::ToggleChat => self.toggle_chat(),
            Action::AiStats => self.toggle_ai_stats(),
            Action::Criteria => self.toggle_criteria_keys(),
            // Nothing to keep running without a project.
            Action::Quit if self.project.is_none() => self.quit_app(projects::Stops::default()),
            Action::Quit => self.open_quit(),
            Action::CyclePane(step) => self.focus_pane(|tab| {
                let shown = tab.shown();
                let current = shown.iter().position(|id| Some(*id) == tab.focused_id())? as isize;
                Some(shown[(current + step).rem_euclid(shown.len() as isize) as usize])
            }),
            _ => {}
        }
    }

    /// Whether the command of the active tab's terminal (see
    /// `Tab::restart_target`) runs again after a restart: flip it, and say
    /// so.
    fn toggle_restart(&mut self) {
        let pane = self.tab().and_then(Tab::restart_target).cloned();
        let project = self.project.clone();
        let record = pane
            .as_ref()
            .zip(project)
            .and_then(|(pane, project)| {
                self.projects
                    .herdr_record_mut(&project, &pane.workspace_id)?
                    .panes
                    .iter_mut()
                    .find(|r| r.pane_id == pane.pane_id)
            })
            .filter(|r| r.command.is_some());
        let summary = match record {
            None => "Nothing runs in this pane".to_owned(),
            Some(record) => {
                let command = record.command.clone().unwrap_or_default();
                if let Some(i) = record.skip.iter().position(|c| *c == command) {
                    record.skip.remove(i);
                    format!("`{command}` runs again after a reboot")
                } else {
                    record.skip.push(command.clone());
                    format!("`{command}` won't run again after a reboot · its tab shows \u{2298}")
                }
            }
        };
        self.projects.save();
        self.toast(summary, Level::Info);
    }

    /// Move the active tab `step` places along the strip (right for
    /// positive), as dragging it does; at either end it stays.
    fn move_tab(&mut self, step: isize) {
        let Some(ws) = self.workspaces.get_mut(self.active_workspace) else {
            return;
        };
        let to = ws.active_tab.saturating_add_signed(step);
        let Some(to) = tab_move_target(&ws.tabs, ws.active_tab, to) else {
            return;
        };
        move_item(&mut ws.tabs, &mut ws.active_tab, to);
        self.reorder_herdr(Reorderable::Tab);
    }

    /// Open `spec` as from the keys: its first item picked, for the
    /// arrow keys and Enter to go on from.
    fn open_menu_by_key(&mut self, spec: MenuSpec) {
        self.open_menu(spec);
        if let Some(menu) = self.overlays.context_menu.as_mut() {
            menu.step_to_end(false);
        }
    }

    /// Open the focused pane's menu (see `pane_bar_menu`) under its bar.
    fn open_pane_menu(&mut self) {
        let Some(tab) = self.tab() else { return };
        let Some(id) = tab.focused_id() else { return };
        let Some((_, rect)) = tab
            .shown_rects(self.content_rect())
            .into_iter()
            .find(|(pane, _)| *pane == id)
        else {
            return;
        };
        let bar = chrome::pane_bar_rects(rect).0;
        // On the bar's label, clear of its buttons: in its middle, where
        // a terminal's command or a web page's address is.
        let on = bar.to_f64().loc + bar.to_f64().size.downscale(2.0).to_point();
        if let Some(mut spec) = self.pane_bar_menu(on) {
            spec.anchor = Rectangle::new(
                (bar.loc.x + MENU_KEY_INDENT, bar.loc.y).into(),
                (0, bar.size.h).into(),
            );
            self.open_menu_by_key(spec);
        }
    }

    /// Open the active workspace's menu (see `sidebar_menu`) under its
    /// sidebar row, scrolled into view first.
    fn open_workspace_menu(&mut self) {
        let w = self.active_workspace;
        let height = self.output_size().h;
        let scroll = self.sidebar_scroll.pos().round() as i32;
        let to = self.sidebar_layout().showing(w, scroll, height);
        if to != scroll {
            self.sidebar_scroll.jump(to as f64);
        }
        let Some(title) = self.sidebar_layout().rows.get(w).map(|row| row.title) else {
            return;
        };
        let on = Point::from((
            title.loc.x as f64 + 1.0,
            title.loc.y as f64 + title.size.h as f64 / 2.0,
        ));
        if let Some(mut spec) = self.sidebar_menu(on) {
            spec.anchor = Rectangle::new(
                (title.loc.x + MENU_KEY_INDENT, title.loc.y).into(),
                (0, title.size.h).into(),
            );
            self.open_menu_by_key(spec);
        }
    }

    /// The shown project and the active workspace's record: whose shells a
    /// venv setting is for.
    fn venv_target(&self) -> Option<(String, String)> {
        let project = self.project.clone()?;
        let workspace = self.workspace()?.record.clone();
        self.record(&workspace)?;
        Some((project, workspace))
    }

    /// Whether new shells of the active workspace activate a venv: flip
    /// between the one they find and none, and say so.
    fn toggle_venv(&mut self) {
        let record = self
            .venv_target()
            .and_then(|(project, workspace)| self.projects.record_mut(&project, &workspace));
        let Some(record) = record else {
            return self.show_notice("No shells here to set a venv for".into());
        };
        record.venv = match record.venv {
            VenvSetting::Off => VenvSetting::Auto,
            _ => VenvSetting::Off,
        };
        let text = venv_notice(&record.venv);
        self.projects.save();
        self.show_notice(text);
    }

    /// Ask zenity for the venv new shells of the active workspace activate,
    /// starting in the one set, else the workspace's folder.
    fn pick_venv(&mut self) {
        let Some((project, workspace)) = self.venv_target() else {
            return self.show_notice("No shells here to set a venv for".into());
        };
        let start = self
            .projects
            .project(&project)
            .and_then(|p| p.workspaces.iter().find(|r| r.id == workspace))
            .map(|r| match &r.venv {
                VenvSetting::Path(path) => r.dir.join(path),
                _ => r.dir.clone(),
            });
        let purpose = PickFor::Venv { project, workspace };
        self.pick_folder("Pick the workspace's Python venv", start, purpose);
    }

    /// zenity gave back `dir` for the venv of `project`'s `workspace`: the
    /// venv, or the `bin` folder in it.
    fn set_venv(&mut self, project: &str, workspace: &str, dir: PathBuf) {
        let venv = if dir.ends_with("bin") && !panes::prepare::is_venv(&dir) {
            dir.parent().map(Path::to_path_buf)
        } else {
            Some(dir.clone())
        };
        let Some(venv) = venv.filter(|venv| panes::prepare::is_venv(venv)) else {
            let dir = tilde(&dir, home_dir().as_deref());
            return self.show_warning(format!("Not a Python venv: {dir}"));
        };
        let Some(record) = self.projects.record_mut(project, workspace) else {
            return;
        };
        // Relative to the workspace's folder when in it, so it moves along.
        let path = venv
            .strip_prefix(&record.dir)
            .map_or_else(|_| venv.clone(), Path::to_path_buf);
        record.venv = VenvSetting::Path(path);
        let text = venv_notice(&record.venv);
        self.projects.save();
        self.show_notice(text);
    }

    /// Flip between light and dark, remembered for the next start.
    /// Flip between the dark and the light look. Following the system's
    /// stops then, and the toast says so.
    pub fn toggle_theme(&mut self) {
        let was_system = self.settings.theme_mode == ThemeMode::System;
        self.set_theme_mode(self.settings.theme().toggled().into());
        if was_system && let Some(toast) = self.toasts.back_mut() {
            toast
                .text
                .push_str(" \u{b7} no longer following the system");
        }
    }

    /// Use `mode`, remembered for the next start.
    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        let before = self.settings.theme();
        self.settings.theme_mode = mode;
        if let Err(err) = projects::write_atomic(&theme_file(), mode.name().as_bytes()) {
            tracing::warn!("saving theme: {err}");
        }
        self.theme_changed(before);
    }

    /// The system's preference came in (see `system_theme`): `dark` or not.
    pub fn system_theme_changed(&mut self, dark: bool) {
        let before = self.settings.theme();
        self.settings.system_dark = dark;
        self.theme_changed(before);
    }

    /// The look was `before` and may be another now: the terminals open
    /// keep their colours (they are passed on their command line), so say
    /// what new ones get.
    fn theme_changed(&mut self, before: Theme) {
        let now = self.settings.theme();
        if now != before {
            self.toast(
                format!("New terminals use the {} theme", now.name()),
                Level::Info,
            );
        }
    }

    /// Focus the pane of the active tab that `pick` returns, if any.
    fn focus_pane(&mut self, pick: impl FnOnce(&Tab) -> Option<u32>) {
        let window = self.tab().and_then(|tab| tab.window(pick(tab)?).cloned());
        if window.is_some() {
            self.focus(window);
        }
    }

    /// Show the active workspace's active tab and focus its window.
    fn show_active(&mut self) {
        self.arrange();
        let target = self.tab().and_then(|tab| {
            tab.focused
                .clone()
                .or_else(|| tab.panes.first().map(|p| p.window.clone()))
        });
        self.focus(target);
        self.sync_feature_panel();
        self.refresh_pointer_focus();
        let project = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id))
            .map(|p| p.name.as_str());
        let title = self
            .workspace()
            .map(|ws| ws.name.as_str())
            .into_iter()
            .chain(project)
            .chain(["gerdr"])
            .collect::<Vec<_>>()
            .join(" — ");
        self.backend.window().set_title(&title);
    }

    /// Drop tabs with no windows left and nothing still starting, then
    /// workspaces with no tabs left.
    fn prune(&mut self) {
        let mut changed = self.pin_feature_tabs();
        self.link_feature_docs();
        changed |= self.groups_in_order();
        for ws in &mut self.workspaces {
            changed |= retain_active(&mut ws.tabs, &mut ws.active_tab, |t| {
                let kept = !t.takes_panes() && t.review().is_none_or(|r| !r.closing);
                kept || !t.panes.is_empty() || !t.expected.is_empty()
            });
        }
        changed |= retain_active(&mut self.workspaces, &mut self.active_workspace, |ws| {
            !ws.tabs.is_empty()
        });
        if changed {
            self.show_active();
            self.refresh_switcher();
        }
    }

    /// Close the terminal windows of tabs hidden for `PARK_AFTER`. Their
    /// herdr panes run on, and `unpark_shown` attaches them again.
    fn park_hidden(&mut self) {
        self.unpark_shown();
        let now = Instant::now();
        self.parking
            .retain(|(_, at)| now.duration_since(*at) < PARK_CLOSE);
        for (w, ws) in self.workspaces.iter_mut().enumerate() {
            let active = ws.active_tab;
            for (t, tab) in ws.tabs.iter_mut().enumerate() {
                if !tab.park_due(w == self.active_workspace && t == active, now) {
                    continue;
                }
                // Another machine's pane is attached another way.
                let local = |p: &&Pane| {
                    p.herdr
                        .as_ref()
                        .is_some_and(|h| machines::work::split_pane(&h.pane_id).is_none())
                };
                for pane in tab.panes.iter().filter(local) {
                    let window = &pane.window;
                    let asked = self.parking.iter().any(|(w, _)| w == window);
                    if asked || self.closing.contains(window) {
                        continue;
                    }
                    if let Some(toplevel) = window.toplevel() {
                        toplevel.send_close();
                        self.parking.push((window.clone(), now));
                    }
                }
            }
        }
    }

    /// Attach again the terminals parked in the tab shown (see
    /// `park_hidden`). One that doesn't start offers Retry.
    fn unpark_shown(&mut self) {
        let w = self.active_workspace;
        let Some(ws) = self.workspaces.get(w) else {
            return;
        };
        let t = ws.active_tab;
        let Some(tab) = ws.tabs.get(t) else { return };
        if !tab.expected.iter().any(|e| e.parked) {
            return;
        }
        let dir = ws.dir.clone();
        for i in 0..self.workspaces[w].tabs[t].expected.len() {
            let e = &self.workspaces[w].tabs[t].expected[i];
            let (true, Some(pane)) = (e.parked, e.herdr.clone()) else {
                continue;
            };
            let pid = self.attach(&pane, &dir);
            let e = &mut self.workspaces[w].tabs[t].expected[i];
            e.parked = false;
            e.started = Instant::now();
            e.pid = pid;
            e.timed_out = pid.is_none();
        }
    }

    /// Forget children that exited, and windows that never showed up for them.
    fn reap_children(&mut self) {
        if self.x11.reap(&self.socket_name) {
            let open_log = ("Open log".to_owned(), MenuAction::OpenLog);
            self.toast_with(
                "The X11 bridge stopped, and X11 apps closed with it".to_owned(),
                Level::Warning,
                Some(open_log),
            );
        }
        let mut exited = Vec::new();
        // Of those, the ones that went wrong.
        let mut failed = Vec::new();
        self.procs
            .children
            .retain_mut(|child| match child.try_wait() {
                Ok(None) => true,
                status => {
                    exited.push(child.id());
                    if !status.is_ok_and(|status| status.is_some_and(|s| s.success())) {
                        failed.push(child.id());
                    }
                    false
                }
            });
        self.kept_client_exited(&exited);
        let now = Instant::now();
        let mut dropped = false;
        // A Zed that exited without a window: the next queued one may start.
        let mut stopped = false;
        // What took too long to show a window: its pane and what it is.
        let mut overdue = Vec::new();
        // Apps that went wrong before they showed a window.
        let mut no_window = Vec::new();
        // Apps that ended well, with no window: maybe they handed over to a
        // copy already running (`--single-instance`).
        let mut handed_over = Vec::new();
        // Tabs showing a window of an X11 app.
        let x11_tabs: Vec<u64> = self
            .workspaces
            .iter()
            .flat_map(|ws| &ws.tabs)
            .filter(|tab| {
                let window_pid = |p: &Pane| self.window_pid(&p.window);
                !tab.expected.is_empty()
                    && tab.panes.iter().any(|p| self.x11.is_client(window_pid(p)))
            })
            .map(|tab| tab.id)
            .collect();
        for tab in self.workspaces.iter_mut().flat_map(|ws| &mut ws.tabs) {
            let mut gone = Vec::new();
            let shows_x11 = x11_tabs.contains(&tab.id);
            tab.expected.retain_mut(|e| {
                // No other window is coming: the app's only one has a fixed
                // size, and took the place of a splash screen (see `place`).
                // Nor after an app's window that closed, if it runs on.
                let no_more = shows_x11 || e.showed_window;
                if no_more && e.waits_for_x11_window() && e.is_overdue(now) {
                    gone.push(e.pane);
                    return false;
                }
                // Another window of a kept app that didn't come back: the
                // app closed it meanwhile, nothing to retry.
                if e.window_of.is_some() && e.is_overdue(now) {
                    gone.push(e.pane);
                    return false;
                }
                if e.pid.is_some_and(|pid| exited.contains(&pid)) {
                    e.exited = Some(now);
                }
                if !e.timed_out && e.is_overdue(now) {
                    e.timed_out = true;
                    overdue.push((e.pane, e.label()));
                }
                // A launched app's window can't be told apart once its
                // processes are gone; a kept one's comes through the
                // server's client, maybe after what started it handed off
                // to the app running there (a second `cursor`).
                let grace = if e.app_id.is_empty() && !e.kept {
                    Duration::ZERO
                } else {
                    HANDOFF_GRACE
                };
                if e.exited.is_none_or(|t| now - t < grace) {
                    return true;
                }
                // A Zed keeps its leaf, for the layout, until Retry or Close.
                if e.app_id == panes::launch::ZED_APP_ID {
                    if !e.timed_out {
                        overdue.push((e.pane, e.label()));
                    }
                    e.pid = None;
                    e.exited = None;
                    e.timed_out = true;
                    stopped = true;
                    return true;
                }
                if !e.showed_window
                    && let Some(app) = e
                        .app_command
                        .as_deref()
                        .and_then(panes::launch::program_name)
                {
                    if e.pid.is_some_and(|pid| failed.contains(&pid)) {
                        no_window.push(app);
                    } else if e.is_launched_app() && !shows_x11 {
                        handed_over.push(app);
                    }
                }
                gone.push(e.pane);
                false
            });
            // The space kept for a window that never came goes to the other panes.
            for pane in gone {
                panes::layout::remove(&mut tab.layout, pane);
                dropped = true;
            }
        }
        if dropped || stopped || !self.procs.old_zed.is_empty() {
            // The next queued windows, and the Zed waiting for the old one
            // to exit.
            dropped |= self.launch_next_zed();
        }
        if dropped {
            self.launch_next_apps();
            self.prune();
            self.arrange();
        }
        // Once per window that took too long or never came (see
        // `Expected::timed_out`).
        for (pane, label) in overdue {
            tracing::warn!("{label} didn't show a window");
            self.toast_not_started(pane, &label);
        }
        for app in no_window {
            tracing::warn!(
                "{app} closed without a window, see {}",
                panes::launch::log_path(&app).display()
            );
            if self.x11.display().is_some() {
                let open_log = ("Open log".to_owned(), MenuAction::OpenLog);
                let name = panes::launch::shown_name(&app);
                let text = format!("{name} closed without a window");
                self.toast_with(text, Level::Error, Some(open_log));
            } else {
                let text = panes::x11::no_bridge_text(panes::launch::shown_name(&app));
                self.report_problem(panes::x11::PROBLEM, text);
            }
        }
        for app in handed_over {
            let name = panes::launch::shown_name(&app);
            self.show_warning(format!(
                "{name} closed without a window; it may be running already"
            ));
        }
        self.procs.retired.retain(|g| group_alive(*g));
        self.poll_picker();
        self.chats_files_poll();
    }

    /// Whether a window shown in a tab belongs to a process of `group`.
    fn group_shows_windows(&self, group: i32) -> bool {
        self.workspaces
            .iter()
            .flat_map(|ws| &ws.tabs)
            .flat_map(|tab| &tab.panes)
            .filter_map(|p| self.window_pid(&p.window))
            .any(|pid| group_of(pid) == group)
    }

    /// The pid of the client showing `window`.
    fn window_pid(&self, window: &Window) -> Option<u32> {
        let dh = &self.display_handle;
        dh.get_client(window.toplevel()?.wl_surface().id())
            .ok()
            .and_then(|client| client.get_credentials(dh).ok())
            .map(|creds| creds.pid as u32)
    }

    /// Start again what pane `pane` (of any tab) waits for and took too
    /// long (see `reap_children`): the process started for it is ended (a
    /// `zed -n` would hand its window to the stuck editor), and a new one
    /// started the way the first was. One that doesn't start gives up its
    /// leaf.
    pub fn retry_expected(&mut self, pane: u32) {
        let found = self.workspaces.iter().enumerate().find_map(|(w, ws)| {
            ws.tabs.iter().enumerate().find_map(|(t, tab)| {
                let i = tab.expected.iter().position(|e| e.pane == pane)?;
                Some((w, t, i))
            })
        });
        let Some((w, t, i)) = found else {
            return;
        };
        if let Some(pid) = self.workspaces[w].tabs[t].expected[i].pid.take() {
            self.end_expected(pid);
        }
        let e = &mut self.workspaces[w].tabs[t].expected[i];
        e.exited = None;
        e.started = Instant::now();
        e.timed_out = false;
        e.closed = false;
        let (app_id, command, herdr_pane) =
            (e.app_id.clone(), e.app_command.clone(), e.herdr.clone());
        let dir = self.workspaces[w].dir.clone();
        let mut dropped = false;
        let started = match (app_id.as_str(), command, herdr_pane) {
            ("zed", ..) => {
                dropped = self.launch_next_zed();
                true
            }
            // Queued by app_id: started in its turn.
            (app_id, Some(_), _) if !app_id.is_empty() => {
                dropped = self.launch_next_apps();
                true
            }
            (_, Some(command), _)
                if panes::launch::uses_keyring(&command) && !sys::keyring::state().ready() =>
            {
                self.workspaces[w].tabs[t].expected[i].held = true;
                self.wait_for_keyring();
                true
            }
            (_, Some(command), _) => match self.start_app(w, t, &command, None) {
                Some(pid) => {
                    self.workspaces[w].tabs[t].expected[i].pid = Some(pid);
                    true
                }
                None => false,
            },
            (_, None, Some(herdr_pane)) => match self.attach(&herdr_pane, &dir) {
                Some(pid) => {
                    self.workspaces[w].tabs[t].expected[i].pid = Some(pid);
                    true
                }
                None => false,
            },
            _ => false,
        };
        if !started {
            let tab = &mut self.workspaces[w].tabs[t];
            if let Some(i) = tab.expected.iter().position(|e| e.pane == pane) {
                let gone = tab.expected.remove(i);
                panes::layout::remove(&mut tab.layout, gone.pane);
                dropped = true;
            }
        }
        if dropped {
            self.prune();
        }
        self.arrange();
    }

    /// End `pid`, started for a window that didn't show up: a `zed -n`
    /// would hand its window to the stuck editor.
    fn end_expected(&mut self, pid: u32) {
        self.procs.zed.retain(|g| *g != pid as i32);
        // A `zed` that started the editor leads its group, and the
        // editor may show other workspaces' windows by now: then only
        // the `zed` itself is ended, not the windows with it.
        // A process, or a process group, gerdr started (see `spawn`).
        if self.group_shows_windows(pid as i32) {
            sys::process::kill_pid(pid, libc::SIGTERM);
        } else {
            sys::process::kill_group(pid as i32, libc::SIGTERM);
        }
    }

    /// Give up on what pane `pane` (of any tab) waits for (see
    /// `retry_expected`): end what was started for it, and the pane goes,
    /// its space to the others.
    pub fn close_expected(&mut self, pane: u32) {
        let found = self.workspaces.iter().enumerate().find_map(|(w, ws)| {
            ws.tabs.iter().enumerate().find_map(|(t, tab)| {
                let i = tab.expected.iter().position(|e| e.pane == pane)?;
                Some((w, t, i))
            })
        });
        let Some((w, t, i)) = found else {
            return;
        };
        let tab = &mut self.workspaces[w].tabs[t];
        let gone = tab.expected.remove(i);
        panes::layout::remove(&mut tab.layout, gone.pane);
        if let Some(pid) = gone.pid {
            self.end_expected(pid);
        }
        if let Some(herdr_pane) = gone.herdr {
            self.close_panes(vec![(None, Some(herdr_pane))]);
        }
        // The next queued windows, if it was on its way.
        self.launch_next_zed();
        self.launch_next_apps();
        self.prune();
        self.arrange();
    }

    /// First commit of a toplevel: put it in the workspace, tab and pane it was started for.
    pub fn place(&mut self, window: Window, app_id: &str) {
        self.unplaced.retain(|w| w != &window);
        let booting = self.booting.iter().position(|(w, _)| w == &window);
        let booting = booting.map(|i| self.booting.remove(i).1);
        let pid = self.window_pid(&window);
        let app_id = app_id.to_ascii_lowercase();
        tracing::debug!("new window app_id={app_id} pid={pid:?}");

        let find = |pred: &dyn Fn(&Expected) -> bool| {
            self.workspaces.iter().enumerate().find_map(|(w, ws)| {
                ws.tabs
                    .iter()
                    .enumerate()
                    .find_map(|(t, tab)| tab.expected.iter().position(pred).map(|e| (w, t, e)))
            })
        };
        // The process we started nearest up the window's own, else its app_id.
        let lineage = pid.map(panes::launch::lineage).unwrap_or_default();
        // A window of an app kept running comes through the client of the
        // project's server: it goes to a pane waiting for such an app, one
        // of its program first (see `keep`).
        let kept = || {
            if !self.keep.is_from_keeper(&lineage) {
                return None;
            }
            let program = |e: &Expected| {
                e.app_command
                    .as_deref()
                    .or(e.window_of.as_ref().map(|(command, _)| command.as_str()))
                    .and_then(panes::launch::program_name)
                    .is_some_and(|program| app_id.contains(&program.to_ascii_lowercase()))
            };
            let other = |e: &Expected| e.window_of.is_some();
            // Another window back to its leaf by its title; any to the
            // app's own leaf; one whose title changed to another's leaf.
            let title = window_title(&window);
            let titled = |e: &Expected| {
                e.window_of
                    .as_ref()
                    .is_some_and(|(_, saved)| Some(saved) == title.as_ref())
            };
            find(&|e| e.kept && titled(e))
                .or_else(|| find(&|e| e.kept && !other(e) && program(e)))
                .or_else(|| find(&|e| e.kept && !other(e)))
                .or_else(|| find(&|e| e.kept && program(e)))
                .or_else(|| find(&|e| e.kept))
        };
        let ours = || {
            lineage
                .iter()
                .find_map(|pid| find(&|e| e.pid == Some(*pid)))
        };
        // A Zed window the shown project waits for: Zed hands windows from
        // one process to another, so it may come from an old one.
        let zed = || find(&|e| e.pid.is_some() && e.app_id == "zed" && app_id.contains(&e.app_id));
        // An X11 app's window comes through the bridge, which doesn't say
        // whose it is: it goes to a launched app waiting for its window, one
        // of its program first. Not a window of a fixed size: that is a splash
        // screen or the like, which goes away before the app's window comes.
        let from_bridge = self.x11.is_client(pid);
        let x11 = || {
            if !from_bridge || is_fixed_size(&window) {
                return None;
            }
            let of_program = |e: &Expected| {
                e.app_command
                    .as_deref()
                    .and_then(panes::launch::program_name)
                    .is_some_and(|program| app_id.contains(&program.to_ascii_lowercase()))
            };
            find(&|e| e.waits_for_x11_window() && of_program(e))
                .or_else(|| find(&Expected::waits_for_x11_window))
        };
        let claimed = kept().or_else(ours).or_else(zed).or_else(x11);
        // A late window of a project switched away from: its processes are
        // on their way out.
        let in_groups = |groups: &[i32]| {
            lineage.iter().any(|pid| {
                groups
                    .iter()
                    .any(|g| *g == *pid as i32 || *g == group_of(*pid))
            })
        };
        if claimed.is_none() && in_groups(&self.procs.retired) {
            if let Some(toplevel) = window.toplevel() {
                toplevel.send_close();
            }
            return;
        }
        let found = claimed.or_else(|| {
            find(&|e| e.pid.is_some() && !e.app_id.is_empty() && app_id.contains(&e.app_id))
        });
        let Some((w, t, e)) = found else {
            // Not one we started: opened from a shell, maybe of a project
            // not shown, or by what gerdr started (a second Zed window).
            let stray = !in_groups(&self.procs.groups);
            if stray && let Some(owner) = self.stray_owner(&lineage) {
                self.held.entry(owner).or_default().push(window);
                return;
            }
            // Another window of an app kept running: it comes back to its
            // pane after a restart (see `Pane::window_of`).
            let window_of = self
                .keep
                .is_from_keeper(&lineage)
                .then(|| self.keep.kept_command(&app_id))
                .flatten();
            // Maybe the splash screen of a launched app (see `x11` above): it
            // shows where the app's window will, and the app is alive, so the
            // wait for that window starts over.
            let waiting = from_bridge
                .then(|| find(&Expected::waits_for_x11_window))
                .flatten();
            if let Some((w, t, e)) = waiting {
                self.workspaces[w].tabs[t].expected[e].started = Instant::now();
            }
            let place = waiting.map(|(w, t, _)| (w, t));
            return self.place_stray(window, stray, window_of, place);
        };
        let expected = &self.workspaces[w].tabs[t].expected[e];
        let since = booting.unwrap_or_else(Instant::now);
        if expected.app_id.contains(panes::web_control::EXTENSION_ID)
            && !self.web.control.follows(expected.pane)
            && since.elapsed() < WEB_PAGE_WAIT
        {
            self.booting.push((window, since));
            return;
        }
        let e = self.workspaces[w].tabs[t].expected.remove(e);
        let mut dropped = self.launch_next_zed();
        dropped |= self.launch_next_apps();
        let pane = Pane {
            id: e.pane,
            window,
            herdr: e.herdr,
            app_command: e.app_command,
            stray: false,
            window_of: e.window_of.map(|(command, _)| command),
            x11_app: e.pid.filter(|_| from_bridge),
            chat: e.chat,
        };
        self.add_pane(w, t, pane, e.focus);
        if dropped {
            // A queued window that didn't start left its leaf, maybe its
            // tab, empty.
            self.prune();
            self.arrange();
        }
    }

    /// Place the windows kept out of sight (see `booting`) whose page the
    /// extension now follows, or that waited long enough.
    pub(crate) fn place_booting(&mut self) {
        for (window, since) in std::mem::take(&mut self.booting) {
            let app_id = window_app_id(&window);
            self.booting.push((window.clone(), since));
            self.place(window, &app_id);
        }
    }

    /// Show `window`, not one gerdr started, in the shown project: split
    /// the focused pane of the current tab along its longer side. Another
    /// window of an app kept running (see `Pane::window_of`) goes where the
    /// app is instead (see `kept_window_place`), and one with a `place`, a
    /// workspace and tab, there.
    fn place_stray(
        &mut self,
        window: Window,
        stray: bool,
        window_of: Option<String>,
        place: Option<(usize, usize)>,
    ) {
        let kept = window_of
            .as_deref()
            .and_then(|command| self.kept_window_place(command));
        let (w, t) = match kept.or(place) {
            Some(place) => place,
            None => {
                if self.workspaces.is_empty() {
                    let ws =
                        self.new_workspace(home_dir().unwrap_or_default(), WorkspaceKind::Project);
                    self.workspaces.push(ws);
                    self.active_workspace = 0;
                }
                let w = self.active_workspace;
                let ws = &mut self.workspaces[w];
                if ws.tabs.get(ws.active_tab).is_none_or(|t| !t.takes_panes()) {
                    ws.tabs.push(Tab::default());
                    ws.active_tab = ws.tabs.len() - 1;
                }
                (w, ws.active_tab)
            }
        };
        let id = self.new_split(w, t);
        let pane = Pane {
            id,
            window,
            herdr: None,
            app_command: None,
            stray,
            window_of,
            x11_app: None,
            chat: None,
        };
        self.add_pane(w, t, pane, true);
    }

    /// A new leaf in tab `t` of workspace `w` for a window to come: split
    /// off the tab's focused pane along its longer side.
    fn new_split(&mut self, w: usize, t: usize) -> u32 {
        let (id, area) = (self.new_pane_id(), self.content_rect());
        self.workspaces[w].tabs[t].split(None, id, None, area);
        id
    }

    /// Put `pane` in tab `t` of workspace `w`, where its leaf is.
    fn add_pane(&mut self, w: usize, t: usize, pane: Pane, focus: bool) {
        let window = pane.window.clone();
        let tab = &mut self.workspaces[w].tabs[t];
        tab.panes.push(pane);
        // Zed and new splits get focus; the terminal under Zed only if nothing is focused yet.
        let takes_focus = focus || tab.focused.is_none();
        if takes_focus {
            tab.focused = Some(window.clone());
        }
        self.arrange();
        if takes_focus && self.is_visible(w, t) {
            self.focus(Some(window));
        }
    }

    /// The project to hold a stray window for, until it is shown, if not
    /// the one shown: the one whose herdr session the nearest process up
    /// `lineage` (from the window's own) runs in. A window of no known
    /// project waits for one to be shown (`""`).
    fn stray_owner(&self, lineage: &[u32]) -> Option<String> {
        let me = std::process::id();
        let owner = lineage
            .iter()
            .take_while(|pid| **pid != me)
            .find_map(|pid| {
                let environ = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
                self.projects.project_of_environ(&environ)
            })
            .flatten();
        match (owner, self.project.as_deref()) {
            (Some(owner), shown) if shown != Some(owner) => Some(owner.to_owned()),
            (None, None) => Some(String::new()),
            _ => None,
        }
    }

    /// Show the windows held for project `id` (and those of no known
    /// project), now that it is shown.
    fn place_held(&mut self, id: &str) {
        let mut windows = self.held.remove(id).unwrap_or_default();
        windows.extend(self.held.remove("").unwrap_or_default());
        for window in windows {
            self.place_stray(window, true, None, None);
        }
    }

    fn is_visible(&self, workspace: usize, tab: usize) -> bool {
        workspace == self.active_workspace
            && self
                .workspaces
                .get(workspace)
                .is_some_and(|ws| ws.active_tab == tab)
    }

    /// Size every pane to its place in its tab's layout and tell the
    /// clients; show only the active tab.
    pub fn arrange(&mut self) {
        self.unpark_shown();
        let scale = self.scale();
        let area = self.content_rect();
        // While a divider moves, clients may skip sizes between frames (Zed
        // otherwise rebuilds its swapchain for every one and falls far behind).
        let resizing = self.mouse.drag.is_some();
        let mut panes = Vec::new();
        for (w, ws) in self.workspaces.iter().enumerate() {
            for (t, tab) in ws.tabs.iter().enumerate() {
                for (id, rect) in tab.shown_rects(area) {
                    let rect = tab.window_rect(id, rect);
                    let Some(window) = tab.window(id).cloned() else {
                        continue;
                    };
                    panes.push((w, t, window, rect));
                }
            }
        }
        for (w, t, window, rect) in panes {
            let Some(toplevel) = window.toplevel() else {
                continue;
            };
            toplevel.with_pending_state(|state| {
                state.size = Some(rect.size);
                state.bounds = Some(rect.size);
                for s in [
                    xdg_toplevel::State::Maximized,
                    xdg_toplevel::State::TiledLeft,
                    xdg_toplevel::State::TiledRight,
                    xdg_toplevel::State::TiledTop,
                    xdg_toplevel::State::TiledBottom,
                ] {
                    state.states.set(s);
                }
                if resizing {
                    state.states.set(xdg_toplevel::State::Resizing);
                } else {
                    state.states.unset(xdg_toplevel::State::Resizing);
                }
            });
            toplevel.send_pending_configure();
            set_preferred_scale(toplevel.wl_surface(), scale);
            let id = toplevel.wl_surface().id();
            if !self.is_visible(w, t) {
                self.pending_place.remove(&id);
                self.space.unmap_elem(&window);
                continue;
            }
            // A window both moving and changing size moves once the client
            // has drawn the new size (see `pending_place`); while a divider
            // moves, it follows the divider. Only a window on screen waits:
            // a hidden one gets no frame callbacks, so a client waiting for
            // one to draw its new size never would, and it would stay
            // hidden for good.
            let size = window.geometry().size;
            let moving = self
                .space
                .element_location(&window)
                .is_some_and(|loc| loc != rect.loc);
            if !resizing && moving && size != rect.size && size.w > 0 && size.h > 0 {
                self.pending_place.insert(id, (size, rect.loc));
            } else {
                self.pending_place.remove(&id);
                self.space.map_element(window, rect.loc, false);
            }
        }
        // The panes under a zoomed one stay off screen until it unzooms.
        let mut hidden = Vec::new();
        for tab in self.workspaces.iter().flat_map(|ws| &ws.tabs) {
            if let Some(zoomed) = tab.zoomed() {
                hidden.extend(
                    tab.panes
                        .iter()
                        .filter(|p| p.id != zoomed)
                        .map(|p| p.window.clone()),
                );
            }
            // A file's tab has none: gerdr paints its page.
            if tab.review().is_some() {
                hidden.extend(tab.panes.iter().map(|p| p.window.clone()));
            }
            // A pane shown as a chat: the chat is painted in its place.
            hidden.extend(
                (tab.panes.iter())
                    .filter(|p| self.chat_shown(p))
                    .map(|p| p.window.clone()),
            );
        }
        for window in hidden {
            if let Some(toplevel) = window.toplevel() {
                self.pending_place.remove(&toplevel.wl_surface().id());
            }
            self.space.unmap_elem(&window);
        }
        self.chats_sync();
    }

    /// Give `window` the keyboard. Focusing a pane under a zoomed one ends
    /// the zoom.
    pub fn focus(&mut self, window: Option<Window>) {
        // A pane shown as a chat keeps the keys off its window: the chat has
        // them (see `chat::view`).
        let chat = window.as_ref().is_some_and(|w| self.window_shows_chat(w));
        let mut unzoomed = false;
        for tab in self.workspaces.iter_mut().flat_map(|ws| ws.tabs.iter_mut()) {
            let zoomed = tab.zoomed();
            for pane in &tab.panes {
                let active = Some(&pane.window) == window.as_ref();
                if active {
                    tab.focused = Some(pane.window.clone());
                    // Closed panes go too: the list stays as long as the tab's panes.
                    tab.recent
                        .retain(|id| *id != pane.id && tab.panes.iter().any(|p| p.id == *id));
                    tab.recent.push(pane.id);
                    if zoomed.is_some_and(|z| z != pane.id) {
                        tab.zoom = None;
                        unzoomed = true;
                    }
                }
                if pane.window.set_activated(active)
                    && let Some(toplevel) = pane.window.toplevel()
                {
                    toplevel.send_pending_configure();
                }
            }
        }
        if unzoomed {
            self.arrange();
        }
        let surface =
            (window.filter(|_| !chat)).and_then(|w| Some(w.toplevel()?.wl_surface().clone()));
        let keyboard = self
            .seat
            .get_keyboard()
            .expect("the seat is given a keyboard at start");
        keyboard.set_focus(self, surface, smithay::utils::SERIAL_COUNTER.next_serial());
    }

    pub fn remove_window(&mut self, surface: &WlSurface) {
        self.pending_place.remove(&surface.id());
        let not_it = |w: &Window| !w.toplevel().is_some_and(|t| t.wl_surface() == surface);
        self.unplaced.retain(not_it);
        self.booting.retain(|(w, _)| not_it(w));
        for windows in self.held.values_mut() {
            windows.retain(not_it);
        }
        self.held.retain(|_, windows| !windows.is_empty());
        let is_it = |p: &Pane| !not_it(&p.window);
        let found = self.workspaces.iter().enumerate().find_map(|(w, ws)| {
            ws.tabs
                .iter()
                .enumerate()
                .find_map(|(t, tab)| tab.panes.iter().position(is_it).map(|p| (w, t, p)))
        });
        let asked = self.closing.iter().any(|w| !not_it(w));
        self.closing.retain(not_it);
        let parked = self
            .parking
            .iter()
            .any(|(w, at)| !not_it(w) && at.elapsed() < PARK_CLOSE);
        self.parking.retain(|(w, _)| not_it(w));
        let Some((w, t, p)) = found else { return };

        let tab = &mut self.workspaces[w].tabs[t];
        let pane = tab.panes.remove(p);
        self.space.unmap_elem(&pane.window);
        // A terminal parked (see `park_hidden`): its leaf waits for the tab
        // to show, as a terminal still to start. Its herdr pane runs on.
        if parked && !asked && pane.herdr.is_some() {
            let focus = tab.focused.as_ref() == Some(&pane.window);
            let mut e = Expected::new(None, "", pane.id, focus);
            e.herdr = pane.herdr;
            e.parked = true;
            e.chat = pane.chat;
            tab.expected.push(e);
            if focus {
                tab.focused = tab.panes.first().map(|p| p.window.clone());
            }
            // Shown again meanwhile: attached again at once.
            self.arrange();
            if self.is_visible(w, t) {
                self.focus(self.workspaces[w].tabs[t].focused.clone());
            }
            return;
        }
        // A Zed that crashed or quit keeps its leaf, for the layout, with a
        // Retry and a Close: Zed runs every workspace's window in one
        // process, so they all go at once.
        if is_zed(&pane.window) && !asked {
            tracing::warn!("a Zed window went away");
            let mut e = Expected::new(None, panes::launch::ZED_APP_ID, pane.id, false);
            e.focus = tab.focused.as_ref() == Some(&pane.window);
            e.app_command = pane.app_command;
            e.timed_out = true;
            e.closed = true;
            tab.expected.push(e);
            if tab.focused.as_ref() == Some(&pane.window) {
                tab.focused = tab.panes.first().map(|p| p.window.clone());
            }
            self.arrange();
            if self.is_visible(w, t) {
                self.focus(self.workspaces[w].tabs[t].focused.clone());
            }
            return;
        }
        // An X11 app's window that closes while the app runs on (a splash
        // screen that didn't look like one, a first dialog): its main window
        // is still to come, and goes in the same place. Without this the tab
        // would close, and that window open in whichever tab is shown then.
        if !asked && pane.x11_app.is_some_and(process_exists) {
            let focus = tab.focused.as_ref() == Some(&pane.window);
            let mut e = Expected::new(pane.x11_app, "", pane.id, focus);
            e.app_command = pane.app_command;
            e.showed_window = true;
            tab.expected.push(e);
            if focus {
                tab.focused = tab.panes.first().map(|p| p.window.clone());
            }
            self.arrange();
            if self.is_visible(w, t) {
                self.focus(self.workspaces[w].tabs[t].focused.clone());
            }
            return;
        }
        // Like herdr: the pane that takes over the space takes the focus too.
        let next = panes::layout::remove(&mut tab.layout, pane.id);
        if tab.focused.as_ref() == Some(&pane.window) {
            let next = next
                .and_then(|id| tab.window(id))
                .or(tab.panes.first().map(|p| &p.window));
            tab.focused = next.cloned();
        }
        self.arrange();
        if self.is_visible(w, t) {
            self.focus(self.workspaces[w].tabs[t].focused.clone());
        }
        self.prune();
    }

    pub fn window_for_surface(&self, surface: &WlSurface) -> Option<Window> {
        self.unplaced
            .iter()
            .chain(self.booting.iter().map(|(w, _)| w))
            .chain(self.held.values().flatten())
            .chain(
                self.workspaces
                    .iter()
                    .flat_map(|ws| &ws.tabs)
                    .flat_map(|t| t.panes.iter().map(|p| &p.window)),
            )
            .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == surface))
            .cloned()
    }

    /// The client surface that gets the pointer at `pos`: none over a divider
    /// or while one, a workspace row or a tab is dragged.
    pub fn pointer_target(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let over_menu = (self.menu_drawn()).is_some_and(|(panel, _)| panel.to_f64().contains(pos));
        let reordering = self.mouse.reorder.is_some_and(|r| r.moving);
        // These take every click.
        if self.grabbing_overlay().is_some() {
            return None;
        }
        // A file's tab, but over its page, the browser's.
        if self.overlay_at(pos) == Some(Overlay::Doc) {
            return None;
        }
        if self.on_footer(pos) {
            return None;
        }
        if over_menu || self.mouse.drag.is_some() || reordering || self.divider_at(pos).is_some() {
            return None;
        }
        // The help panel and the unzoom button take the clicks on them.
        if self.help_hit(pos).is_some() || self.unzoom_button_at(pos).is_some() {
            return None;
        }
        self.surface_under(pos)
    }

    pub fn surface_under(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.space
            .element_under(pos)
            .and_then(|(window, location)| {
                window
                    .surface_under(pos - location.to_f64(), WindowSurfaceType::ALL)
                    .map(|(s, p)| (s, (p + location).to_f64()))
            })
    }

    /// What the tabs of `ws` show.
    fn tab_views(&self, ws: &Workspace) -> Vec<TabView> {
        let feature = self.feature_of_workspace(ws);
        ws.tabs
            .iter()
            .map(|tab| {
                // A feature's file's tab, by what it shows.
                if let Some(doc) = tab.review().and_then(|r| r.wd.doc()) {
                    return TabView {
                        title: doc.tab_title().into(),
                        ..TabView::default()
                    };
                }
                // The feature panel's tab.
                if tab.is_feature() {
                    let stage = feature.map(|f| f.current().map_or("Done", |s| s.label()));
                    return TabView {
                        title: "Feature".into(),
                        pinned: true,
                        stage,
                        ..TabView::default()
                    };
                }
                // A tab is named after its first window's title.
                let main = tab.shown().first().and_then(|id| tab.window(*id));
                let title: Option<String> = main.and_then(|window| {
                    with_states(window.toplevel()?.wl_surface(), |states| {
                        let data = states
                            .data_map
                            .get::<XdgToplevelSurfaceData>()?
                            .lock()
                            .expect("toplevel data lock poisoned");
                        data.title.clone().or_else(|| data.app_id.clone())
                    })
                });
                let detail = tab.herdr_tab_id().and_then(|id| self.session.tabs.get(id));
                let mut view = TabView::derive(
                    tab.label.as_deref(),
                    title.as_deref(),
                    detail,
                    &self.session.agents,
                );
                // As its agent's row in the sidebar (see `agent_views`).
                if view.status != Some(panes::herdr::AgentStatus::Blocked)
                    && tab
                        .herdr_panes()
                        .any(|h| !self.pane_paused(&h.pane_id) && self.stage_turn_at(&h.pane_id))
                {
                    view.status = Some(panes::herdr::AgentStatus::Blocked);
                }
                let record = tab.restart_target().and_then(|p| self.pane_record(p));
                view.restart = record.and_then(|r| {
                    let command = r.command.as_ref()?;
                    Some(!r.skip.contains(command))
                });
                let focused = tab.focused_id().or_else(|| tab.shown().first().copied());
                view.github = focused
                    .and_then(|id| tab.panes.iter().find(|p| p.id == id))
                    .and_then(|p| p.app_command.as_deref())
                    .is_some_and(github::ci::is_github_page);
                view.zoomed = tab.zoomed().is_some();
                // Checks not ended, or sandbox commands still running.
                let runs = |id: &str| {
                    detail.is_some_and(|d| {
                        d.panes
                            .iter()
                            .any(|p| p.pane_id == id && chrome::runs_program(p))
                    })
                };
                view.running = feature.is_some_and(|f| {
                    tab.herdr_panes().any(|h| {
                        features::stages::checks::check_runs_in(f, &h.pane_id)
                            || (features::stages::gerdr_sandbox::sandbox_pane(f, &h.pane_id)
                                && runs(&h.pane_id))
                    })
                });
                view
            })
            .collect()
    }

    /// What each workspace row in the sidebar shows, with the tabs of each.
    fn workspace_views(&self) -> Vec<(WorkspaceView, Vec<TabView>)> {
        self.workspaces
            .iter()
            .enumerate()
            .map(|(w, ws)| {
                let tabs = self.tab_views(ws);
                let mut view = WorkspaceView::new(ws.name.clone(), ws.kind, &tabs);
                match ws.kind {
                    WorkspaceKind::Cursor => view.icon = self.cursor_icon(),
                    WorkspaceKind::Project | WorkspaceKind::Terminal => {}
                }
                view.ci = self.ci_view(ws);
                view.side = ws.side;
                view.restart = self.has_restarts(w);
                view.errors = self
                    .workspace_service_errors(w)
                    .iter()
                    .filter(|g| !g.seen)
                    .count();
                // Not under what covers the sidebar, where it cannot be
                // clicked.
                let strip_here = self.hover.strip == Some(w)
                    && self.hover.strip_record.as_deref() == Some(ws.record.as_str());
                if strip_here && !self.overlays.sidebar_covered() {
                    view.picks = self
                        .launcher
                        .cli_agents
                        .iter()
                        .map(|agent| agent.icon)
                        .collect();
                }
                view.more_agents = self
                    .cursor_history(w)
                    .1
                    .into_iter()
                    .map(|chat| chrome::AgentView::cursor(chat).label())
                    .collect();
                // Cursor's chats under it count as its tabs' agents do.
                view.status = self
                    .cursor
                    .chats
                    .iter()
                    .filter(|chat| self.cursor_chat_place(chat) == Some(w))
                    .map(|chat| chat.status)
                    .chain(view.status)
                    .max_by_key(|s| chrome::urgency(*s));
                if let Some(git) = self.git.status.get(&ws.dir) {
                    // Without herdr the panes don't report a branch: take the folder's.
                    view.branch = view.branch.or_else(|| {
                        Some(git.branch.clone().unwrap_or_else(|| "detached HEAD".into()))
                    });
                    view.git = Some(git.clone());
                }
                // A feature's own workspace: called after it, its stage
                // marks on its header.
                if let Some(feature) = self.workspace_feature(w) {
                    view.name =
                        features::workspace::feature_label(&ws.name, &ws.dir, &feature.title);
                    view.feature = Some(self.feature_card(feature));
                }
                // Folded by hand, else while quiet and not the active one.
                view.folded = self
                    .workspace_folded(w)
                    .unwrap_or_else(|| w != self.active_workspace && view.is_quiet());
                (view, tabs)
            })
            .collect()
    }

    /// Show project `id`: the project shown now keeps running in the
    /// background. A project without workspaces asks for a folder.
    pub fn switch_project(&mut self, id: &str) {
        self.ask_switch(projects::quit::Switch {
            id: id.to_owned(),
            then: projects::quit::Then::Enter {
                pick: true,
                folders: Vec::new(),
            },
            created: false,
        });
    }

    /// Show project `id` as `enter_project_now` does, opening `folders` in
    /// it; when its session doesn't run and it has start commands, once
    /// they are done (see `hook_done`). The project shown stays meanwhile.
    fn enter_project(&mut self, id: &str, pick: bool, folders: Vec<PathBuf>) {
        // Not even its start commands: they belong to the gerdr it is open in.
        if self.open_elsewhere(id) {
            return self.refuse_open(id);
        }
        if self.project.as_deref() != Some(id)
            && !self.life.stopping.contains(id)
            && let Some(project) = self.projects.project(id)
        {
            let name = project.name.clone();
            let cold = || {
                !Hook::BeforeStart.line(project).is_empty()
                    && !panes::herdr::is_running(&project.session)
            };
            let still_starting = self.life.starting.contains(id);
            if still_starting || cold() {
                self.life.pending_enter = Some(PendingEnter {
                    id: id.to_owned(),
                    pick,
                    folders,
                });
                if still_starting {
                    return self.show_notice(format!("{name} is still starting"));
                }
                if self.run_hook(id, Hook::BeforeStart) {
                    return self.show_notice(format!("Starting {name}…"));
                }
                // They couldn't run: start it anyway.
                let pending = self.life.pending_enter.take();
                return self.enter_project_now(
                    id,
                    pick,
                    pending.map(|p| p.folders).unwrap_or_default(),
                );
            }
        }
        self.enter_project_now(id, pick, folders);
    }

    /// Show project `id`, opening `folders` in it; if it has no workspaces
    /// and `pick`, ask for a folder to open in it. The project left, if any,
    /// is remembered for `switch_to_last_project`, and a notice says it
    /// keeps running.
    fn enter_project_now(&mut self, id: &str, pick: bool, folders: Vec<PathBuf>) {
        // Another project was asked for since.
        self.life.pending_enter = None;
        if !self.show_project(id, pick) {
            return;
        }
        self.open_pending_shared(id);
        for folder in folders {
            self.open_project(folder);
        }
    }

    /// Show project `id`; if it has no workspaces and `pick`, ask for a
    /// folder to open in it. Whether it is shown now.
    fn show_project(&mut self, id: &str, pick: bool) -> bool {
        if self.project.as_deref() == Some(id) {
            self.overlays.welcome = None;
            return true;
        }
        let Some((session, name)) = self
            .projects
            .project(id)
            .map(|p| (p.session.clone(), p.name.clone()))
        else {
            tracing::warn!("no project {id}");
            return false;
        };
        // Its server is going down: attaching now would lose it.
        if self.life.stopping.contains(id) {
            self.show_notice(format!("{name} is still stopping"));
            return false;
        }
        if self.open_elsewhere(id) {
            self.refuse_open(id);
            return false;
        }
        // Open in another gerdr as well (`--attach`): a Zed and VS Codes of
        // their own here.
        let alongside = self.life.attach
            && self
                .life
                .project_lock
                .as_ref()
                .is_none_or(|lock| lock.id() != id)
            && projects::lock::dir().is_some_and(|dir| projects::lock::is_open_elsewhere(&dir, id));
        // Taken before the lock held is let go of, so no other gerdr comes
        // in between when it is this project's (see `reload_projects`).
        // Without one, another gerdr would take this project too; without a
        // runtime folder no gerdr can tell, so it is shown regardless.
        let lock = match projects::lock::dir() {
            Some(dir) => match projects::lock::ProjectLock::take(&dir, id) {
                Ok(lock) => Some(lock),
                Err(err) => {
                    tracing::warn!("locking project {id} open: {err}");
                    self.refuse_unlocked(id);
                    return false;
                }
            },
            None => None,
        };
        let left = self.project.clone();
        self.detach_project();
        self.life.project_lock = lock;
        let lease_dir = feature::lease::lock_dir(&projects::data_dir());
        self.life.lease_lock = projects::lock::ProjectLock::take(&lease_dir, id)
            .inspect_err(|err| tracing::warn!("saying project {id} is open: {err}"))
            .ok();
        self.overlays.welcome = None;
        self.overlays.quit = None;
        self.overlays.restart = None;
        self.overlays.checkout = None;
        self.overlays.confirm = None;
        self.overlays.tasks_panel = None;
        self.overlays.machines_panel = None;
        self.features.dialog = None;
        self.features.panel = None;
        self.project = Some(id.to_owned());
        // Another gerdr may have shown it since they were read: what it
        // saved is what shows, and what saves from here.
        self.load_features();
        let instance = if alongside {
            format!("{id}@{}", self.socket_name.to_string_lossy())
        } else {
            id.to_owned()
        };
        let home = home_dir().unwrap_or_default();
        self.instance_dir = panes::launch::instance_dir(&home, &instance);
        self.zed_data = panes::launch::zed_data_dir(&home, &self.instance_dir);
        // Before what it restores asks for its apps kept running.
        self.attach_keeper();
        self.load_inbox();
        self.projects.last_active = Some(id.to_owned());
        if let Some(project) = self.projects.project_mut(id) {
            project.last_used = crate::sys::clock::now_secs();
            project.state = RunState::Kept;
        }
        self.projects.save();
        self.launcher.frecency.touch(&format!("project:{id}"));
        self.connect_herdr(&session);
        // Without herdr, what comes back without it still does.
        if self.session.herdr.is_none() {
            self.restore_saved(true);
        }
        self.life.running.insert(id.to_owned(), true);
        self.place_held(id);
        self.show_active();
        self.show_last_tab();
        self.open_pending_feature(id);
        if let Some(left) = left {
            // Asked for when switching (see `ask_switch`).
            let stops = self
                .life
                .stop_left
                .take()
                .filter(|(stop, _)| *stop == left)
                .map(|(_, stops)| stops)
                .unwrap_or_default();
            let name = |id: &str| self.projects.project(id).map(|p| p.name.clone());
            if let (Some(new), Some(old)) = (name(id), name(&left)) {
                let created = self.life.just_created.as_deref() == Some(id);
                let notice = if stops.session {
                    projects::stop_notice(&new, &old, created)
                } else {
                    projects::switch_notice(&new, &old, created)
                };
                self.show_success(notice);
                self.life.just_created = None;
            }
            if stops.any() {
                self.stop_project_now(&left, stops);
            }
            self.life.previous_project = Some(left);
        }
        if pick && self.workspaces.is_empty() {
            self.pick_workspace(WorkspaceKind::Project);
        }
        true
    }

    /// Whether project `id` is open in another gerdr, and so not to be
    /// shown here: never when started with `--attach`.
    fn open_elsewhere(&self, id: &str) -> bool {
        !self.life.attach
            && self.life.attach_once.as_deref() != Some(id)
            && self.project.as_deref() != Some(id)
            && self
                .life
                .project_lock
                .as_ref()
                .is_none_or(|lock| lock.id() != id)
            && projects::lock::dir().is_some_and(|dir| projects::lock::is_open_elsewhere(&dir, id))
    }

    /// Show project `id` here although another gerdr has it open, as
    /// `--attach` does for every project: the refusal's "Join here".
    pub fn attach_project(&mut self, id: &str) {
        self.life.attach_once = Some(id.to_owned());
        self.switch_project(id);
    }

    /// Say that project `id` isn't shown because another gerdr has it
    /// open: on the welcome screen when nothing is shown, else in a toast.
    fn refuse_open(&mut self, id: &str) {
        let name = self.projects.project(id).map_or(id, |p| p.name.as_str());
        let why = format!("{name} is open in another gerdr: pick another, or join it here");
        if self.project.is_some() {
            let join = (
                "Join here".to_owned(),
                MenuAction::AttachProject(id.to_owned()),
            );
            let text = format!("{name} is open in another gerdr");
            return self.toast_with(text, Level::Warning, Some(join));
        }
        if self.overlays.welcome.is_none() {
            self.open_welcome(false);
        }
        if let Some(welcome) = self.overlays.welcome.as_mut() {
            welcome.refused = Some(why);
        }
    }

    /// Say that project `id` isn't shown because its lock couldn't be
    /// taken, so other gerdrs couldn't tell it is open here: on the welcome
    /// screen when nothing is shown, else in an error toast.
    fn refuse_unlocked(&mut self, id: &str) {
        let name = self.projects.project(id).map_or(id, |p| p.name.as_str());
        let text = format!("Couldn't open {name}: gerdr couldn't mark it as open here");
        if self.project.is_some() {
            let open_log = ("Open log".to_owned(), MenuAction::OpenLog);
            return self.toast_with(text, Level::Error, Some(open_log));
        }
        // Nothing shown keeps no lock, as one kept over a reload would.
        self.life.project_lock = None;
        if self.overlays.welcome.is_none() {
            self.open_welcome(false);
        }
        if let Some(welcome) = self.overlays.welcome.as_mut() {
            welcome.refused = Some(text);
        }
    }

    /// Let go of the project shown: stop following its session, close the
    /// windows gerdr started for it (its terminals keep running in herdr)
    /// and end their processes a moment later, hold those its shells opened
    /// for when it is shown again, and forget what was shown. Children are
    /// still reaped.
    fn detach_project(&mut self) {
        // Its tabs go: the history keeps them under ids that outlive them.
        let kept = self.park_visits();
        if self.record_tabs() | kept {
            self.projects.save();
        }
        for token in std::mem::take(&mut self.session.sources) {
            self.loop_handle.remove(token);
        }
        self.session.poke = None;
        self.life.project_lock = None;
        let project = self.project.clone().unwrap_or_default();
        let panes: Vec<Pane> = self
            .workspaces
            .drain(..)
            .flat_map(|ws| ws.tabs)
            .flat_map(|tab| tab.panes)
            .collect();
        for pane in panes {
            if pane.stray {
                self.held
                    .entry(project.clone())
                    .or_default()
                    .push(pane.window);
            } else if !self.is_kept_window(&pane.window)
                && let Some(toplevel) = pane.window.toplevel()
            {
                toplevel.send_close();
            }
        }
        // Its apps kept running stay on their server (see `keep`).
        self.detach_keeper();
        self.retire_children();
        if let Some((mut picker, _)) = self.overlays.picker.take() {
            let _ = picker.kill();
            let _ = picker.wait();
        }
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            self.space.unmap_elem(&window);
        }
        // The rest of its herdr session goes (`sources` and `poke` went above).
        self.session = state::Session::default();
        self.git.status.clear();
        self.git.read_at.clear();
        self.hover.pane_bar = None;
        self.active_workspace = 0;
        self.mouse.drag = None;
        self.mouse.reorder = None;
        self.mouse.pane_drop = None;
        self.overlays.context_menu = None;
        self.hover.tooltip.hide();
        self.overlays.rename = None;
        self.stop_key_repeat();
        self.overlays.switcher = None;
        self.overlays.project_menu = None;
        self.worktrees.close();
        self.repos.close();
        self.inbox.close();
        self.overlays.scrollback = None;
        self.hover.header = false;
        self.project = None;
        self.focus(None);
    }

    /// End the process groups gerdr started for the project shown, once
    /// their windows had `CLOSE_GRACE` to close: each child led its own, so
    /// this takes down what it handed off to too (Zed's editor). Their
    /// windows that still show up are closed (see `place`), and the next
    /// Zed waits for the old one to exit (see `launch_next_zed`).
    fn retire_children(&mut self) {
        let groups = std::mem::take(&mut self.procs.groups);
        self.procs.retired.extend(&groups);
        self.retire_shared();
        self.procs.old_zed.append(&mut self.procs.zed);
        self.procs.old_zed_until = Some(Instant::now() + CLOSE_GRACE + ZED_EXIT_WAIT);
        let end = move |_, _: &mut (), _: &mut Gerdr| {
            for &group in &groups {
                // A process group gerdr started.
                sys::process::kill_group(group, libc::SIGTERM);
            }
            TimeoutAction::Drop
        };
        let timer = Timer::from_duration(CLOSE_GRACE);
        if let Err(err) = self.loop_handle.insert_source(timer, end) {
            tracing::warn!("ending the old project's processes: {err}");
            // Its windows had no time to close.
            self.kill_children();
        }
    }

    /// End every process group gerdr started, and those retired still
    /// waiting to be ended.
    fn kill_children(&mut self) {
        let groups = std::mem::take(&mut self.procs.groups);
        self.retire_shared();
        for &group in groups.iter().chain(&self.procs.retired) {
            // A process group gerdr started.
            sys::process::kill_group(group, libc::SIGTERM);
        }
        self.procs.retired.extend(groups);
    }

    /// Ask the windows of the project shown to close, and give them
    /// `CLOSE_GRACE` to, say to save their work, running `event_loop`
    /// meanwhile.
    fn close_windows(&mut self, event_loop: &mut EventLoop<'static, Gerdr>) {
        // Those of apps kept running stay open on their server (see `keep`).
        let windows: Vec<Window> = self
            .workspaces
            .iter()
            .flat_map(|ws| &ws.tabs)
            .flat_map(|tab| &tab.panes)
            .filter(|p| !p.stray && !self.is_kept_window(&p.window))
            .map(|p| p.window.clone())
            .collect();
        for toplevel in windows.iter().filter_map(Window::toplevel) {
            toplevel.send_close();
        }
        let _ = self.display_handle.flush_clients();
        let deadline = Instant::now() + CLOSE_GRACE;
        let open = |state: &Gerdr| {
            windows.iter().any(|w| {
                state
                    .workspaces
                    .iter()
                    .flat_map(|ws| &ws.tabs)
                    .any(|tab| tab.panes.iter().any(|p| p.window == *w))
            })
        };
        while open(self) && Instant::now() < deadline {
            if let Err(err) = event_loop.dispatch(Some(Duration::from_millis(50)), self) {
                return tracing::warn!("closing windows: {err}");
            }
        }
    }

    /// Start a new, empty project called `name` and show it.
    pub fn create_project(&mut self, name: &str) {
        let id = self.add_project(name);
        self.ask_switch(projects::quit::Switch {
            id,
            then: projects::quit::Then::Enter {
                pick: true,
                folders: Vec::new(),
            },
            created: true,
        });
    }

    /// A new, empty project called `name`; returns its id. A herdr session
    /// or project file left behind by a forgotten project isn't reused.
    fn add_project(&mut self, name: &str) -> String {
        let name = name.trim();
        let mut taken: Vec<String> = self
            .projects
            .projects
            .iter()
            .map(|p| p.id.clone())
            .collect();
        let id = loop {
            let refs: Vec<&str> = taken.iter().map(String::as_str).collect();
            let id = projects::slugify(name, &refs);
            let left_behind = panes::herdr::session_dir(&projects::session_name(&id)).exists()
                || projects::project_file(&id).exists();
            if !left_behind || taken.len() > 1000 {
                break id;
            }
            taken.push(id);
        };
        let now = crate::sys::clock::now_secs();
        self.projects.projects.push(projects::Project {
            id: id.clone(),
            name: name.to_owned(),
            session: projects::session_name(&id),
            created: now,
            last_used: now,
            state: RunState::Kept,
            workspaces: Vec::new(),
            before_start: String::new(),
            after_stop: String::new(),
            tickets: Vec::new(),
            workflow: projects::Workflow::default(),
            shared_base: None,
        });
        self.projects.save();
        id
    }

    /// Start a new project called `name` and show it, opening `folder` in
    /// it as a workspace of `kind`, if given; without one, it starts empty.
    pub fn create_project_with(
        &mut self,
        name: &str,
        folder: Option<PathBuf>,
        kind: WorkspaceKind,
    ) {
        // A project already on a folder with a shared file is the one it
        // sets up: shown, the file its base from then on (see `shared_sync`).
        let sharing = folder
            .as_deref()
            .and_then(|f| Some((f, self.project_sharing(f)?)));
        if let Some((folder, (id, project))) = sharing {
            let place = crate::sys::paths::tilde(folder, home_dir().as_deref());
            self.show_notice(format!(
                "{project} is on {place} already: showing it. What you set up differently stays yours"
            ));
            return self.switch_project(&id);
        }
        let id = self.add_project(name);
        // A folder with a shared file starts the project as the file says.
        let folder = match folder.as_deref().map(projects::shared::read) {
            Some(Ok(Some(shared))) => {
                let home = folder.unwrap_or_default();
                self.take_shared(&id, home, &shared);
                None
            }
            Some(Err(err)) => {
                tracing::warn!("{err}");
                self.show_error(err);
                folder
            }
            _ => folder,
        };
        self.ask_switch(projects::quit::Switch {
            id,
            then: projects::quit::Then::Open { folder, kind },
            created: true,
        });
    }

    /// The project (id and name) whose home is `folder`, when `folder`
    /// holds a shared file.
    fn project_sharing(&self, folder: &Path) -> Option<(String, String)> {
        if !folder.join(projects::shared::FILE).is_file() {
            return None;
        }
        let canon = |dir: PathBuf| dir.canonicalize().unwrap_or(dir);
        let folder = canon(folder.to_path_buf());
        let project = (self.projects.projects.iter())
            .find(|p| projects::shared::home(p).is_some_and(|home| canon(home) == folder))?;
        Some((project.id.clone(), project.name.clone()))
    }

    /// Show project `id`, just made, opening `folder` in it as a workspace
    /// of `kind`, if given.
    fn enter_project_with(&mut self, id: &str, folder: Option<PathBuf>, kind: WorkspaceKind) {
        // The switch's notice says it was made, if there is one.
        self.life.just_created = Some(id.to_owned());
        self.enter_project(id, false, Vec::new());
        match (folder, kind) {
            (Some(folder), WorkspaceKind::Project) => self.open_project(folder),
            (Some(folder), WorkspaceKind::Terminal) => self.open_terminal(folder),
            (_, WorkspaceKind::Cursor) => self.open_cursor(None),
            (None, _) => {}
        }
        // No switch said so: nothing was shown before.
        if self.life.just_created.take().is_some()
            && let Some(name) = self.projects.project(id).map(|p| p.name.clone())
        {
            self.show_success(format!("Created {name}"));
        }
    }

    /// Rename project `id` to `name` (trimmed; not to nothing); its id and
    /// session stay.
    pub fn rename_project(&mut self, id: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let Some(project) = self.projects.project_mut(id) else {
            return tracing::warn!("no project {id} to rename");
        };
        project.name = name.to_owned();
        self.projects.save();
        self.refresh_project_menu();
    }

    /// Keep project `id`'s start and stop commands, `before` and `after`.
    pub fn set_project_commands(&mut self, id: &str, before: String, after: String) {
        let Some(project) = self.projects.project_mut(id) else {
            return tracing::warn!("no project {id} to keep commands for");
        };
        if project.before_start == before && project.after_stop == after {
            return;
        }
        project.before_start = before;
        project.after_stop = after;
        let name = project.name.clone();
        self.projects.save();
        self.show_success(format!("Saved {name}'s start and stop commands"));
    }

    /// Stop project `id`'s herdr session, off the event loop, and its apps
    /// kept running (see `keep`), as far as `stops` says, without asking
    /// (`stop_project` asks); not the shown one. `project_stopped` takes it
    /// from there.
    pub fn stop_project_now(&mut self, id: &str, stops: projects::Stops) {
        if self.project.as_deref() == Some(id) {
            return tracing::warn!("not stopping project {id}: it is the one shown");
        }
        let Some(session) = self.projects.project(id).map(|p| p.session.clone()) else {
            return tracing::warn!("no project {id} to stop");
        };
        if stops.apps {
            self.stop_kept(id);
        }
        // Only its apps: the project runs on.
        if !stops.session || !self.life.stopping.insert(id.to_owned()) {
            if self.life.forget_after_stop.remove(id) {
                self.forget_project_now(id);
            } else if let Some(new) = self.life.id_after_stop.remove(id) {
                self.change_project_id_now(id, &new);
            }
            return;
        }
        // Neither running nor stopped until it answers.
        self.life.running.remove(id);
        if self.life.stop_status.is_none() {
            let (tx, rx) = channel::channel::<(String, bool)>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg((id, stopped)) = event {
                    state.project_stopped(&id, stopped);
                }
            });
            match inserted {
                Ok(_) => self.life.stop_status = Some(tx),
                Err(err) => {
                    self.life.stopping.remove(id);
                    return tracing::warn!("stopping project {id}: {err}");
                }
            }
        }
        let Some(tx) = self.life.stop_status.clone() else {
            self.life.stopping.remove(id);
            return;
        };
        let id = id.to_owned();
        std::thread::spawn(move || {
            let stopped = match panes::herdr::stop_server(&session) {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!("stopping project {id}'s herdr session: {err}");
                    false
                }
            };
            let _ = tx.send((id, stopped));
        });
    }

    /// Project `id`'s session was asked to stop, and `stopped` says whether
    /// it did: then it counts as stopped, and the windows held for it close.
    fn project_stopped(&mut self, id: &str, stopped: bool) {
        self.life.stopping.remove(id);
        let forget = self.life.forget_after_stop.remove(id);
        let new_id = self.life.id_after_stop.remove(id);
        let Some(name) = self.projects.project(id).map(|p| p.name.clone()) else {
            return;
        };
        if !stopped {
            // Whether it still runs is found out again.
            self.check_running();
            let kept = match (forget, &new_id) {
                (true, _) => "; it is kept",
                (false, Some(_)) => "; its id stays",
                (false, None) => "",
            };
            return self.show_error(format!("Couldn't stop {name}{kept}"));
        }
        self.life.running.insert(id.to_owned(), false);
        if let Some(project) = self.projects.project_mut(id) {
            project.state = RunState::Stopped;
        }
        self.projects.save();
        self.run_hook(id, Hook::AfterStop);
        // They go from `held` once closed (see `remove_window`).
        let held = self.held.get(id).into_iter().flatten();
        for toplevel in held.filter_map(Window::toplevel) {
            toplevel.send_close();
        }
        if forget {
            self.forget_project_now(id);
            return self.show_success(format!("Stopped and forgot {name}"));
        }
        if let Some(new) = new_id {
            // Its own toast says so, or why not.
            return self.change_project_id_now(id, &new);
        }
        self.refresh_project_menu();
        self.show_success(format!("Stopped {name}"));
    }

    /// Show the project shown before this one, if it is still there.
    pub fn switch_to_last_project(&mut self) {
        let Some(id) = self.life.previous_project.clone() else {
            return;
        };
        if self.projects.project(&id).is_some() {
            self.switch_project(&id);
        }
    }

    /// Forget project `id` without asking (`forget_project` asks while it
    /// runs). Not the shown one. The welcome screen and the project menu
    /// show it gone.
    pub fn forget_project_now(&mut self, id: &str) {
        if self.project.as_deref() == Some(id) {
            return tracing::warn!("not forgetting project {id}: it is the one shown");
        }
        self.projects.projects.retain(|p| p.id != id);
        if self.projects.last_active.as_deref() == Some(id) {
            self.projects.last_active = None;
        }
        if self.life.previous_project.as_deref() == Some(id) {
            self.life.previous_project = None;
        }
        self.projects.save();
        self.refresh_project_menu();
        let rows = self.project_rows();
        if let Some(welcome) = self.overlays.welcome.as_mut() {
            welcome.set_projects(rows);
        }
    }

    /// The projects for the welcome screen, most recently used first, by id;
    /// `running` is left `None`.
    pub fn project_rows(&self) -> Vec<(String, chrome::ProjectRow)> {
        let now = crate::sys::clock::now_secs();
        let home = home_dir();
        let mut projects: Vec<_> = self.projects.projects.iter().collect();
        projects.sort_by_key(|p| std::cmp::Reverse(p.last_used));
        projects
            .into_iter()
            .map(|p| {
                let dirs: Vec<&Path> = p.workspaces.iter().map(|w| w.dir.as_path()).collect();
                let row = chrome::ProjectRow {
                    name: p.name.clone(),
                    detail: project_detail(&dirs, home.as_deref()),
                    ago: crate::sys::clock::ago(now, p.last_used),
                    running: None,
                    current: self.project.as_deref() == Some(p.id.as_str()),
                };
                (p.id.clone(), row)
            })
            .collect()
    }

    /// End gerdr, stopping what `stops` says of the project. It counts as
    /// stopped only once its session is.
    pub fn quit_app(&mut self, stops: projects::Stops) {
        // Best effort: their rsync stops rather than going on alone.
        self.ai_work.stop_pulls();
        self.take_web_urls(panes::web_pages::read_now(
            self.web_panes(),
            &self.instance_dir,
        ));
        self.record_tabs();
        self.web.close_web_control();
        let stopped = stops.session && self.stop_session();
        // Its apps kept running go if asked: their windows close with the
        // others (see `close_windows`).
        if stops.apps
            && let Some(id) = self.project.clone()
        {
            self.stop_kept(&id);
        }
        if stopped
            && let Some(project) = self
                .project
                .as_deref()
                .and_then(|id| self.projects.project(id))
        {
            let line = Hook::AfterStop.line(project);
            if !line.is_empty() {
                let dir = projects::hooks::project_dir(project);
                projects::hooks::spawn_detached(&project.id, Hook::AfterStop, line, &dir);
            }
        }
        if let Some(project) = self
            .project
            .clone()
            .and_then(|id| self.projects.project_mut(&id))
        {
            project.state = if stopped {
                RunState::Stopped
            } else {
                RunState::Kept
            };
        }
        // Opened again as big, with the sidebar as wide.
        let size = self.output_size();
        self.projects.window_size = Some((size.w, size.h));
        // Kept at the default text size, so it opens as many characters wide.
        self.projects.sidebar_width = Some(from_text(self.sidebar_width));
        self.projects.dock_share = Some(self.doc_share);
        self.keep_nav(true);
        self.projects.save();
        self.close_cursor_socket();
        self.loop_signal.stop();
    }

    /// Stop the shown project's herdr session, which saves its layout
    /// first, even if gerdr lost touch with it; whether it is stopped now.
    fn stop_session(&mut self) -> bool {
        let Some(session) = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id))
            .map(|p| p.session.clone())
        else {
            return false;
        };
        let stopped = match self.session.herdr.as_mut() {
            Some(herdr) => herdr.stop(),
            None if panes::herdr::is_running(&session) => {
                panes::herdr::Herdr::on_socket(panes::herdr::socket_path(&session)).stop()
            }
            // Nothing runs.
            None => return true,
        };
        match stopped {
            Ok(()) => true,
            // It may go before it answers.
            Err(_) if !panes::herdr::is_running(&session) => true,
            Err(err) => {
                tracing::warn!("stopping the project's herdr session: {err}");
                false
            }
        }
    }

    /// Show what gerdr was started for: project `name` (by id or name,
    /// made if there is none), opening `folders` in it; else, with folders,
    /// the last project shown (or a new one named after the first folder,
    /// when there is none or another gerdr has it open); else the last
    /// project shown if it was left running, or the welcome screen. A
    /// project another gerdr has open isn't shown (see `refuse_open`).
    /// Without herdr, projects can't run: the welcome screen says so.
    fn start_project(&mut self, name: Option<&str>, folders: Vec<PathBuf>) {
        if !panes::herdr::is_installed() {
            let skipped = match name {
                Some(name) => format!(": {name} isn't shown"),
                None => String::new(),
            };
            problems::report(
                "herdr",
                format!(
                    "herdr isn't installed: install it and put it on PATH to run projects{skipped}"
                ),
            );
            return self.open_welcome(false);
        }
        let last = self
            .projects
            .last_active
            .clone()
            .filter(|id| self.projects.project(id).is_some());
        let id = match name {
            Some(name) => {
                let found = self
                    .projects
                    .projects
                    .iter()
                    .find(|p| p.id == name || p.name == name);
                match found {
                    Some(project) => project.id.clone(),
                    None => self.add_project(name),
                }
            }
            // Not into a project another gerdr has open.
            None if !folders.is_empty() => last
                .filter(|id| !self.open_elsewhere(id))
                .unwrap_or_else(|| {
                    let dir = folders[0].canonicalize().unwrap_or(folders[0].clone());
                    let name = dir
                        .file_name()
                        .map_or("project".into(), |n| n.to_string_lossy().into_owned());
                    self.add_project(&name)
                }),
            None => match last {
                Some(id)
                    if self
                        .projects
                        .project(&id)
                        .is_some_and(|p| p.state == RunState::Kept) =>
                {
                    id
                }
                _ => return self.open_welcome(false),
            },
        };
        self.enter_project(&id, folders.is_empty(), folders);
    }

    /// Run project `id`'s `hook` commands off the event loop, if it has
    /// any (start commands not twice at once); `hook_done` takes it from
    /// there. Whether they started.
    fn run_hook(&mut self, id: &str, hook: Hook) -> bool {
        let Some(project) = self.projects.project(id) else {
            return false;
        };
        let line = hook.line(project).to_owned();
        if line.is_empty() || (hook == Hook::BeforeStart && self.life.starting.contains(id)) {
            return false;
        }
        // One just made from a shared file has no workspace yet: its home.
        let dir = (self.life.open_shared.as_ref())
            .filter(|(of, _)| of == id)
            .map_or_else(
                || projects::hooks::project_dir(project),
                |(_, home)| home.clone(),
            );
        if self.life.hook_status.is_none() {
            let (tx, rx) = channel::channel::<projects::hooks::Done>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg((id, hook, result)) = event {
                    state.hook_done(&id, hook, result);
                }
            });
            match inserted {
                Ok(_) => self.life.hook_status = Some(tx),
                Err(err) => {
                    tracing::warn!("running project {id}'s {}: {err}", hook.label());
                    return false;
                }
            }
        }
        let Some(tx) = self.life.hook_status.clone() else {
            return false;
        };
        if hook == Hook::BeforeStart {
            self.life.starting.insert(id.to_owned());
        }
        projects::hooks::spawn(id.to_owned(), hook, line, dir, tx);
        true
    }

    /// Run project `id`'s start commands again, whether its session runs or
    /// not.
    pub fn run_start_commands(&mut self, id: &str) {
        let Some(project) = self.projects.project(id) else {
            return;
        };
        let name = project.name.clone();
        if Hook::BeforeStart.line(project).is_empty() {
            self.show_notice(format!("{name} has no start commands"));
        } else if self.life.starting.contains(id) {
            self.show_notice(format!("{name}'s start commands are running"));
        } else if self.run_hook(id, Hook::BeforeStart) {
            self.show_notice(format!("Running {name}'s start commands…"));
        }
    }

    /// Project `id`'s `hook` commands ended as `result` says. Once its start
    /// commands are done, the project waiting for them is shown.
    fn hook_done(&mut self, id: &str, hook: Hook, result: Result<(), String>) {
        let mut entered = false;
        if hook == Hook::BeforeStart {
            self.life.starting.remove(id);
            if self.life.pending_enter.as_ref().is_some_and(|p| p.id == id)
                && let Some(PendingEnter { id, pick, folders }) = self.life.pending_enter.take()
            {
                self.enter_project_now(&id, pick, folders);
                entered = true;
            }
        }
        let Some(name) = self.projects.project(id).map(|p| p.name.clone()) else {
            return;
        };
        // After the switch's notice, so it wins.
        match result {
            Err(err) => self.show_error(format!("{name}'s {} failed: {err}", hook.label())),
            Ok(()) if hook == Hook::BeforeStart && !entered => {
                self.show_success(format!("{name}'s start commands are done"));
            }
            Ok(()) => {}
        }
    }

    /// What the sidebar and tab strip should show right now. Taken once
    /// per frame: what moves with time (the tooltip's wait, the toasts'
    /// stay) is moved on here first.
    fn chrome_view(&mut self) -> ChromeView {
        let now = Instant::now();
        self.tick_scrolls(now);
        self.chat_scroll_tick(now);
        self.hover.tooltip.tick(now);
        self.expire_toasts(now);
        let mut doc_tab = self.sync_doc_tab();
        let doc_page = self.doc_page_view();
        let flat = doc_tab.is_some();
        // Under a dialog or a panel (a fix's commit over the review) the
        // file's tab takes no keys: its footer offers none, as the page's.
        if let Some(view) = doc_tab
            .as_mut()
            .filter(|_| self.grabbing_overlay().is_some())
        {
            view.hints.clear();
        }
        // Worked out once for the strip, the sidebar and the inbox.
        let (workspaces, tabs) = self.workspace_views_and_tabs();
        let agents = self.agent_views();
        let tab_strip = self.tab_hover_tick(now, &workspaces, tabs, &agents);
        let sidebar_state = self.sidebar_state(now, &workspaces, &agents);
        let inbox = self.inbox_view_with(&workspaces, &agents);
        let ws = self.workspace();
        let active = ws.map(|_| self.active_workspace);
        let area = self.content_rect();
        let tab = self.tab();
        let focused_pane = tab.filter(|_| !flat).and_then(|tab| {
            let focused = tab.focused_id()?;
            let (id, rect) = tab
                .shown_rects(area)
                .into_iter()
                .find(|(id, _)| *id == focused)?;
            tab.has_bar(id).then_some(rect)
        });
        let placeholders = tab.map_or(Vec::new(), |tab| {
            tab.expected_rects(area)
                .into_iter()
                .map(|(expected, rect)| PlaceholderView {
                    rect,
                    label: expected.label(),
                    since: expected.started,
                    timed_out: expected.timed_out,
                    closed: expected.closed,
                    held: expected.held && !expected.timed_out,
                })
                .collect()
        });
        let project = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id))
            .map(|p| p.name.clone());
        let tasks = self.tasks();
        ChromeView {
            now,
            pointer: self.mouse.pos,
            help_pinned: self.hover.help_pinned,
            help_hover: self
                .hover
                .help
                .filter(|_| self.ui.keys.prefix_armed || self.hover.help_pinned),
            sidebar: chrome::SidebarView {
                workspaces,
                agents,
                active,
                project,
                header_lit: self.hover.header || self.overlays.project_menu.is_some(),
                features: self.feature_rows(),
                state: sidebar_state,
            },
            pulse: ui::anim::pulse(self.start_time, now),
            tab_strip,
            focused_pane,
            pane_drop: self.pane_drop_rect(),
            placeholders,
            chats: match flat {
                true => Vec::new(),
                false => self.chat_views(),
            },
            context_menu: self.overlays.context_menu.as_ref().map(ContextMenu::view),
            tooltip: self.hover.tooltip.view(),
            switcher: self.overlays.switcher_view(),
            prefix: (self.ui.keys.prefix_armed || self.hover.help_pinned)
                .then(|| self.shown_help()),
            welcome: self.welcome_view(),
            quit: self.quit_view(),
            shot_viewer: self.shot_viewer_view(),
            restart: self.restart_view(),
            checkout: self.checkout_view(),
            confirm: self
                .overlays
                .confirm
                .as_ref()
                .map(ui::confirm::ConfirmDialog::view),
            new_feature: self.new_feature_view(),
            finding_dialog: self.finding_dialog_view(),
            identity: self.identity_view(),
            machine: self.machine_view(),
            commands: self.commands_view(),
            features: self.feature_tab_view(),
            project_menu: self.project_menu_view(),
            worktrees: self.worktrees_view(),
            repos: self.repos_view().filter(|_| self.repos.is_open()),
            doc_tab,
            inbox,
            scrollback: self.scrollback_view(),
            stats: self.ai_stats_view(),
            criteria_strip: self.criteria_strip_view(),
            toasts: self.toast_views(),
            // A file's tab is flat: its page has no bar (see `doc_tab`).
            pane_bars: match flat {
                true => Vec::new(),
                false => self.pane_bar_views(),
            },
            footer: self.footer_view(&tasks),
            tasks: self.tasks_view(),
            machines: self.machines_panel_view(),
            unzoom: self.unzoom_button().filter(|_| !flat).map(|(_, rect)| rect),
            theme: self.settings.theme(),
            density: self.settings.density,
            sidebar_width: self.sidebar_width,
            size: self.output_size(),
            repos_rect: self.repos_rect(),
            doc_tab_rect: self.review_area(),
            doc_page,
            scale: self.scale(),
        }
    }
}

impl crate::state::KeyState {
    /// The keys pressing `action` after the prefix, as the help panel
    /// says them ("Ctrl+B Shift+Q"), if any do.
    pub fn action_keys(&self, action: Action) -> Option<String> {
        let help = self.keymap.help();
        help.rows
            .iter()
            .zip(&help.presses)
            .find_map(|((keys, _), presses)| {
                let at = presses
                    .iter()
                    .position(|press| *press == Some(HelpPress::Action(action)))?;
                let key = keys.split(" / ").nth(at)?;
                Some(format!("{} {key}", help.prefix))
            })
    }
}

impl crate::state::Procs {
    /// Whether the Zed of a project switched away from is still on its way
    /// out: a `zed -n` would hand its window to it, to be ended with it.
    /// Waited for until `old_zed_until`.
    fn old_zed_running(&mut self) -> bool {
        self.old_zed.retain(|g| group_alive(*g));
        if self.old_zed_until.is_some_and(|t| Instant::now() >= t) {
            self.old_zed.clear();
        }
        !self.old_zed.is_empty()
    }
}

impl crate::state::Session {
    /// Whether the commands saved for the panes are kept whatever the panes
    /// look like: the server restarted a moment ago, and they are still
    /// being run again.
    fn restoring(&self) -> bool {
        self.restored_at
            .is_some_and(|at| at.elapsed() < RESTORE_PROTECT)
    }
    /// Have the agents and tabs read again soon, off the event loop.
    fn poke_herdr(&self) {
        if let Some(poke) = &self.poke {
            let _ = poke.send(());
        }
    }
    /// The cards of herdr's agents in workspace `ws`, by tab.
    fn herdr_cards(&self, ws: &Workspace) -> Vec<AgentView> {
        {
            {
                let Some(id) = ws.herdr_id() else {
                    return Vec::new();
                };
                let tab_of = |pane_id: &str| {
                    ws.tabs
                        .iter()
                        .position(|t| t.herdr_panes().any(|p| p.pane_id == pane_id))
                };
                let mut cards: Vec<_> = self
                    .agents
                    .iter()
                    .filter(|a| a.workspace_id == id)
                    .map(|a| (tab_of(&a.pane_id), a))
                    .collect();
                // By tab, keeping herdr's order within one.
                cards.sort_by_key(|(tab, _)| tab.unwrap_or(usize::MAX));
                let pane_of = |a: &panes::herdr::AgentInfo| {
                    self.tabs
                        .get(&a.tab_id)?
                        .panes
                        .iter()
                        .find(|p| p.pane_id == a.pane_id)
                };
                // Unnamed, it goes by its tab's name: a stage's agent says
                // its stage ("claude · Plan").
                cards
                    .into_iter()
                    .map(|(t, a)| {
                        let mut view = AgentView::new(a, pane_of(a));
                        if view.name.is_none() {
                            view.name = t.and_then(|t| ws.tabs[t].label.clone());
                        }
                        view
                    })
                    .collect()
            }
        }
    }
}

impl crate::state::Settings {
    /// The look in use: the mode chosen, by what the system prefers.
    pub fn theme(&self) -> Theme {
        self.theme_mode.resolve(self.system_dark)
    }
    /// How high the tab strip is, at the density chosen.
    pub fn tab_strip_height(&self) -> i32 {
        chrome::tab_strip_height(self.density)
    }
}

/// Whether `action`, picked with the prefix, works while `over` has the
/// keys: as `input` decides it. A dialog takes every key; the welcome
/// screen only what acts on gerdr itself; a panel that and the keys of
/// the panels, its own closing it again.
fn prefix_works(over: Overlay, action: Action) -> bool {
    let facts = over.facts();
    facts.toggled_by == Some(action) || facts.works_over(&action)
}

/// Move the item at `active` to place `to`, keeping `active` on it.
fn move_item<T>(items: &mut Vec<T>, active: &mut usize, to: usize) {
    if *active != to && *active < items.len() && to < items.len() {
        let item = items.remove(*active);
        items.insert(to, item);
        *active = to;
    }
}

/// Remove the items failing `keep`, keeping `active` on the same item (or on
/// the one that took its place). Returns whether anything was removed.
fn retain_active<T>(items: &mut Vec<T>, active: &mut usize, keep: impl Fn(&T) -> bool) -> bool {
    let before = items.len();
    let mut new_active = *active;
    let mut idx = 0;
    items.retain(|item| {
        let kept = keep(item);
        if !kept && idx < *active {
            new_active -= 1;
        }
        idx += 1;
        kept
    });
    *active = new_active.min(items.len().saturating_sub(1));
    items.len() != before
}

/// How big gerdr's window opens the first time, in logical pixels; after,
/// as it was left.
const WINDOW_SIZE: (i32, i32) = (1400, 900);

/// The look to start with: the later choice of the theme toggle (kept in
/// `theme_file`) and `[ui] theme` (`named`): the file's when it was
/// written after the toggle, else the toggle's; the system's by default.
fn start_theme(named: Option<ThemeMode>) -> ThemeMode {
    let file = theme_file();
    let toggled = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| ThemeMode::from_name(&s));
    let toggled_at = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    match (named, toggled) {
        (Some(named), Some(toggled)) => match (config::modified(), toggled_at) {
            (Some(written), Some(at)) if at > written => toggled,
            _ => named,
        },
        (named, toggled) => named.or(toggled).unwrap_or_default(),
    }
}

/// Where the theme choice (system, dark or light) is kept between runs.
fn theme_file() -> PathBuf {
    home_dir()
        .unwrap_or_default()
        .join(".local/share/gerdr/theme")
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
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
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(|d| PathBuf::from(d).join("mise")))
        .unwrap_or_else(|| home.join(".local/share/mise"));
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
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home_dir().unwrap_or_default().join(".local/state"))
        .join("gerdr")
}

pub fn set_preferred_scale(surface: &WlSurface, scale: f64) {
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |_, states, _| with_fractional_scale(states, |fs| fs.set_preferred_scale(scale)),
        |_, _, _| true,
    );
}

#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(args) = command_line() else {
        return Ok(());
    };
    init_logging();
    // Before the window opens, which takes the size it was left at.
    let (store, loaded) = projects::Store::load();

    extend_path();
    leave_service_manager();
    // The portal can be slow to answer: asked now, alongside the setup.
    let system_theme = sys::system_theme::read();

    let mut event_loop: EventLoop<'static, Gerdr> = EventLoop::try_new()?;
    let display: Display<Gerdr> = Display::new()?;
    let dh = display.handle();

    let (mut backend, winit_loop) = host_window(&store)?;
    let (wayland, socket, _globals) = wayland(&dh, &mut backend)?;
    let output = wayland.output.clone();

    let settings = config::load();
    let (mut state, saved_machines, settings_problems) =
        new_gerdr(&event_loop, dh, backend, wayland, settings, &store, &args);
    state.rescale();
    features::stages::shot_images::warm();
    register_sources(&event_loop, socket, display, winit_loop, output)?;
    start(
        &mut state,
        store,
        loaded,
        system_theme,
        saved_machines,
        settings_problems,
        args,
    );

    // Send what the loop queued for the clients (a paste's request to the
    // app that copied, say) right away: drawing, which flushes too, stops
    // while the host doesn't show gerdr.
    event_loop.run(None, &mut state, |state| {
        // Once all an event did is done: a tab shown on the way to
        // another isn't a visit.
        state.note_visit();
        let _ = state.display_handle.flush_clients();
    })?;

    shut_down(state, &mut event_loop);
    Ok(())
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
    // The phone view, served on its own: no window, no compositor.
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(phone::COMMAND) {
        phone::run(args.next().as_deref());
        return None;
    }
    // Before anything starts: a mistyped option must not open a gerdr.
    match parse_args(std::env::args_os().skip(1)) {
        Ok(args) => Some(args),
        Err(ArgError::Help) => {
            print!("{USAGE}");
            None
        }
        Err(ArgError::Version) => {
            println!("gerdr {}", env!("CARGO_PKG_VERSION"));
            None
        }
        Err(ArgError::Bad(why)) => {
            eprint!("gerdr: {why}\n{USAGE}");
            std::process::exit(2);
        }
    }
}

/// Open the host window gerdr draws in, at the size it was left at (as
/// `store` has it), and its event source.
fn host_window(
    store: &projects::Store,
) -> Result<(WinitGraphicsBackend<GlesRenderer>, winit::WinitEventLoop), Box<dyn std::error::Error>>
{
    // Host window.
    let attrs = WindowAttributes::default()
        .with_title("gerdr")
        .with_name("gerdr", "gerdr")
        .with_window_icon(panes::app_icons::window_icon())
        .with_inner_size({
            let (w, h) = store.window_size.unwrap_or(WINDOW_SIZE);
            smithay::reexports::winit::dpi::LogicalSize::new(w.max(320) as f64, h.max(240) as f64)
        });
    Ok(winit::init_from_attributes::<GlesRenderer>(attrs)?)
}

/// The Wayland side gerdr's apps reach, made before `Gerdr` holds it (see
/// `wayland`).
struct Wayland {
    output: Output,
    space: Space<Window>,
    dmabuf_state: DmabufState,
    seat_state: SeatState<Gerdr>,
    seat: Seat<Gerdr>,
    primary_selection_state: PrimarySelectionState,
    data_control_state: DataControlState,
    ext_data_control_state: ExtDataControlState,
    socket_name: OsString,
    instance_dir: PathBuf,
    zed_data: PathBuf,
}

/// The output's and dmabuf's globals, kept for the whole run.
type KeptGlobals = (
    smithay::reexports::wayland_server::backend::GlobalId,
    smithay::wayland::dmabuf::DmabufGlobal,
);

/// Set up what gerdr's apps reach: the output mirroring the host window,
/// the dmabuf, seat and clipboard globals, and the apps' Wayland socket
/// with this gerdr's data dirs named after it. Also the socket's event
/// source, and the ids of the globals kept for the whole run.
fn wayland(
    dh: &DisplayHandle,
    backend: &mut WinitGraphicsBackend<GlesRenderer>,
) -> Result<(Wayland, ListeningSocketSource, KeptGlobals), Box<dyn std::error::Error>> {
    // Output that mirrors the host window.
    let output = Output::new(
        "gerdr".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "gerdr".into(),
            model: "nested".into(),
        },
    );
    let output_global = output.create_global::<Gerdr>(dh);
    let mode = Mode {
        size: backend.window_size(),
        refresh: 60_000,
    };
    output.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        Some(Scale::Fractional(backend.window().scale_factor())),
        Some((0, 0).into()),
    );
    output.set_preferred(mode);

    // linux-dmabuf with v4 feedback so EGL/Vulkan clients (Zed, Alacritty) render on the GPU.
    let mut dmabuf_state = DmabufState::new();
    let formats = backend.renderer().dmabuf_formats();
    let render_node = EGLDevice::device_for_display(backend.renderer().egl_context().display())
        .ok()
        .and_then(|dev| dev.try_get_render_node().ok().flatten());
    let feedback = render_node.and_then(|node| {
        DmabufFeedbackBuilder::new(node.dev_id(), formats.clone())
            .build()
            .ok()
    });
    let dmabuf_global = match feedback {
        Some(fb) => dmabuf_state.create_global_with_default_feedback::<Gerdr>(dh, &fb),
        None => dmabuf_state.create_global::<Gerdr>(dh, formats),
    };

    let mut seat_state = SeatState::new();
    let mut seat: Seat<Gerdr> = seat_state.new_wl_seat(dh, "gerdr");
    seat.add_keyboard(Default::default(), REPEAT_DELAY as i32, REPEAT_RATE as i32)?;
    seat.add_pointer();

    let mut space = Space::default();
    space.map_output(&output, (0, 0));

    // Data control lets clipboard tools such as wl-copy set the selection
    // without a window of their own; without it they open one to get the
    // keyboard focus, and gerdr would tile it as a pane.
    let primary_selection_state = PrimarySelectionState::new::<Gerdr>(dh);
    let data_control_state =
        DataControlState::new::<Gerdr, _>(dh, Some(&primary_selection_state), |_| true);
    let ext_data_control_state =
        ExtDataControlState::new::<Gerdr, _>(dh, Some(&primary_selection_state), |_| true);

    // Wayland socket for the children. A fixed name, so shells that outlive
    // gerdr in herdr still reach the next one.
    let socket = ListeningSocketSource::with_name("gerdr-0")
        .or_else(|_| ListeningSocketSource::new_auto())?;
    let socket_name = socket.socket_name().to_os_string();
    // Until a project is shown, the apps' data dirs are this gerdr's own.
    let home = home_dir().unwrap_or_default();
    let instance_dir = panes::launch::instance_dir(&home, &socket_name.to_string_lossy());
    let zed_data = panes::launch::zed_data_dir(&home, &instance_dir);
    let wayland = Wayland {
        output,
        space,
        dmabuf_state,
        seat_state,
        seat,
        primary_selection_state,
        data_control_state,
        ext_data_control_state,
        socket_name,
        instance_dir,
        zed_data,
    };
    Ok((wayland, socket, (output_global, dmabuf_global)))
}

/// Make the `Gerdr` value gerdr starts with, from the config file's
/// `settings`, the store and the command line, and start its X11 bridge.
/// Also the config file's machines and problems, taken in later (see
/// `start`).
fn new_gerdr(
    event_loop: &EventLoop<'static, Gerdr>,
    dh: DisplayHandle,
    backend: WinitGraphicsBackend<GlesRenderer>,
    wayland: Wayland,
    settings: config::Settings,
    store: &projects::Store,
    args: &Args,
) -> (
    Gerdr,
    std::collections::BTreeMap<String, config::Addresses>,
    Vec<String>,
) {
    let Wayland {
        output,
        space,
        dmabuf_state,
        seat_state,
        seat,
        primary_selection_state,
        data_control_state,
        ext_data_control_state,
        socket_name,
        instance_dir,
        zed_data,
    } = wayland;
    let config::Settings {
        keymap,
        apps,
        ui,
        git: git_config,
        linear,
        keep: keep_apps,
        agents: agent_config,
        machines: saved_machines,
        services: service_settings,
        terminal,
        fixes,
        notifications,
        sounds,
        skills,
        effort,
        problems: settings_problems,
    } = settings;
    ui::anim::set_motion(ui.motion);
    feature::agents::set_effort_defaults(effort);
    chrome::set_text_size(f32::from(ui.text_size));
    let mut state = Gerdr {
        start_time: Instant::now(),
        display_handle: dh.clone(),
        loop_signal: event_loop.get_signal(),
        loop_handle: event_loop.handle(),
        backend,
        output: output.clone(),
        space,
        popups: PopupManager::default(),
        unplaced: Vec::new(),
        workspaces: Vec::new(),
        active_workspace: 0,
        chrome: Chrome::new(),
        inotify: sys::inotify_limit::Watch::default(),
        sidebar_width: at_text(store.sidebar_width.unwrap_or(SIDEBAR_WIDTH))
            .clamp(at_text(SIDEBAR_MIN_WIDTH), at_text(SIDEBAR_MAX_WIDTH)),
        machines: machines::Machines::default(),
        features: features::Features::default(),
        code_reviews: Default::default(),
        next_pane: 0,
        sidebar_scroll: ui::scroll::Scroll::default(),
        sidebar_shown: None,
        pending_place: HashMap::new(),
        socket_name: socket_name.clone(),
        instance_dir,
        zed_data,
        test_runs: Vec::new(),
        worktrees: git::worktrees::Worktrees::default(),
        repos: git::repos::Repos {
            same_branches: git_config.same_branches,
            top_branches: git_config.top_branches,
            ..Default::default()
        },
        inbox: inbox::Inbox {
            linear,
            ..Default::default()
        },
        agent_since: HashMap::new(),
        projects: projects::Store::default(),
        project: None,
        doc_tab_shown: None,
        doc_share: chrome::DOCK_SHARE,
        criteria_strip: Default::default(),
        chats: Default::default(),
        toasts: VecDeque::new(),
        shared_generation: 0,
        order_pending: HashSet::new(),
        service_errors: projects::services::ServiceErrors::new(service_settings),
        pane_job_tx: None,
        held: HashMap::new(),
        booting: Vec::new(),
        closing: Vec::new(),
        parking: Vec::new(),
        ai_work: ai_work::Live::off(),
        compositor_state: CompositorState::new::<Gerdr>(&dh),
        xdg_shell_state: XdgShellState::new::<Gerdr>(&dh),
        xdg_decoration_state: XdgDecorationState::new::<Gerdr>(&dh),
        shm_state: ShmState::new::<Gerdr>(&dh, vec![]),
        dmabuf_state,
        output_manager_state: OutputManagerState::new_with_xdg_output::<Gerdr>(&dh),
        seat_state,
        data_device_state: DataDeviceState::new::<Gerdr>(&dh),
        primary_selection_state,
        data_control_state,
        ext_data_control_state,
        host_clipboard: sys::clipboard::HostClipboard::init(&event_loop.handle()),
        viewporter_state: ViewporterState::new::<Gerdr>(&dh),
        fractional_scale_state: FractionalScaleManagerState::new::<Gerdr>(&dh),
        cursor_shape_state: CursorShapeManagerState::new::<Gerdr>(&dh),
        seat,
        x11: panes::x11::Bridge::default(),
        launcher: state::Launcher {
            frecency: Frecency::load(),
            recent_dirs: Vec::new(),
            zoxide: None,
            profile_imports: None,
            apps,
            installed: Vec::new(),
            installed_tx: None,
            cli_agents: agents::cli::installed(&agent_config),
        },
        settings: state::Settings {
            theme_mode: start_theme(ui.theme),
            system_dark: true,
            density: ui.density,
            zoom: ui.zoom,
            needs_you: ui.needs_you,
            agent_hooks: ui.agent_hooks,
            notify: notifications.enabled,
            sounds,
            live_config_reload: terminal.live_config_reload,
            fixes,
            settings_modified: config::modified(),
            show_footer: ui.footer,
            agent_config,
            skills,
        },
        ui: ui::keys::Ui {
            keys: state::KeyState {
                keymap,
                ..Default::default()
            },
        },
        key_repeat: None,
        mouse: state::Mouse {
            drag: None,
            reorder: None,
            reload_hold: None,
            pane_drop: None,
            chrome_cursor: CursorIcon::Default,
            pos: (0.0, 0.0).into(),
            last_press: None,
            scrolling: false,
            press_count: 0,
            field_edge: None,
            field_scroll_due: false,
            field_drag: false,
            repos_rows_drag: false,
            repos_editor_drag: false,
            repos_drag_edge: None,
            thumb_drag: None,
        },
        hover: state::Hover {
            footer: None,
            help_pinned: false,
            help: None,
            tab: ui::anim::Hover::default(),
            sidebar: ui::anim::Hover::default(),
            tooltip: TooltipState::default(),
            strip: None,
            strip_record: None,
            strip_due: None,
            strip_timed: false,
            header: false,
            pane_bar: None,
        },
        overlays: state::Overlays {
            shot_viewer: None,
            tasks_panel: None,
            machines_panel: None,
            rename: None,
            picker: None,
            context_menu: None,
            switcher: None,
            welcome: None,
            scrollback: None,
            scrollback_reading: None,
            project_menu: None,
            quit: None,
            restart: None,
            checkout: None,
            confirm: None,
            ai_stats: None,
            ai_stats_behind: None,
        },
        ci: state::CiWatch {
            repos: HashMap::new(),
            asked: Vec::new(),
            states: HashMap::new(),
            pending: false,
            again: false,
            sender: None,
        },
        git: state::GitWatch {
            status: HashMap::new(),
            pending: false,
            again: false,
            read: None,
            repo_pages: HashMap::new(),
            read_at: HashMap::new(),
            busy_at: HashMap::new(),
        },
        nav: state::Nav {
            history: Default::default(),
            pending: None,
            kept: None,
        },
        keep: state::Keep {
            kept: Vec::new(),
            apps: keep_apps,
            keeper: None,
            warned: false,
            phone: Default::default(),
        },
        procs: state::Procs {
            children: Vec::new(),
            groups: Vec::new(),
            retired: Vec::new(),
            zed: Vec::new(),
            old_zed: Vec::new(),
            old_zed_until: None,
        },
        life: state::Life {
            stop_left: None,
            project_lock: None,
            lease_lock: None,
            attach: args.attach,
            running: HashMap::new(),
            running_status: None,
            stop_status: None,
            hook_status: None,
            starting: HashSet::new(),
            pending_enter: None,
            open_shared: None,
            sides_home: None,
            shared_watch: None,
            shared_marks: Vec::new(),
            shared_told: std::collections::BTreeSet::new(),
            shared_clones: None,
            home_clone: None,
            clone_all: None,
            stopping: HashSet::new(),
            forget_after_stop: HashSet::new(),
            id_after_stop: HashMap::new(),
            just_created: None,
            attach_once: None,
            previous_project: None,
        },
        web: state::Web {
            pending: false,
            control: panes::web_control::WebControl::default(),
        },
        cursor: state::CursorWatch {
            reads: Default::default(),
            chats: Vec::new(),
            idle: Vec::new(),
            poke: None,
            socket: None,
            opened: None,
        },
        notices: state::Notices {
            notifier: None,
            activation: None,
            host_focused: true,
            idle: None,
            last_input: None,
            pusher: None,
            pushed: HashMap::new(),
            held: Vec::new(),
            paste: None,
            copied: None,
        },
        session: state::Session {
            herdr: None,
            agents: Vec::new(),
            seen_sent: HashSet::new(),
            tabs: HashMap::new(),
            blocked_since: HashMap::new(),
            agent_statuses: HashMap::new(),
            sources: Vec::new(),
            poke: None,
            idle_since: HashMap::new(),
            tabs_changed: None,
            pane_leaders: HashMap::new(),
            last_commands: HashMap::new(),
            pane_jobs: HashMap::new(),
            closed_workspaces: HashMap::new(),
            gone_since: HashMap::new(),
            closing_records: HashSet::new(),
            restored_at: None,
            replay_pending: HashSet::new(),
        },
    };
    state.x11.ensure(&socket_name);
    (state, saved_machines, settings_problems)
}

/// Register the event sources the loop follows: the apps' socket and
/// their requests, the host window's events (drawing each frame on
/// `output`), and the timers reaping children and cutting big logs.
fn register_sources(
    event_loop: &EventLoop<'static, Gerdr>,
    socket: ListeningSocketSource,
    display: Display<Gerdr>,
    winit_loop: winit::WinitEventLoop,
    output: Output,
) -> Result<(), Box<dyn std::error::Error>> {
    event_loop
        .handle()
        .insert_source(socket, |stream, _, state| {
            if let Err(err) = state
                .display_handle
                .insert_client(stream, Arc::new(ClientState::default()))
            {
                tracing::warn!("client insert failed: {err}");
            }
        })?;
    event_loop.handle().insert_source(
        Generic::new(
            display,
            Interest::READ,
            smithay::reexports::calloop::Mode::Level,
        ),
        |_, display, state| {
            // Safety: the display is never dropped while the loop runs.
            if let Err(err) = unsafe { display.get_mut().dispatch_clients(state) } {
                tracing::warn!("dispatching Wayland clients: {err}");
            }
            Ok(PostAction::Continue)
        },
    )?;

    let mut damage_tracker = OutputDamageTracker::from_output(&output);
    let mut bench = bench::Bench::from_env();
    let mut lag_logged: Option<Instant> = None;
    event_loop
        .handle()
        .insert_source(winit_loop, move |event, _, state| match event {
            WinitEvent::Resized { size, .. } => {
                state.output.change_current_state(
                    Some(Mode {
                        size,
                        refresh: 60_000,
                    }),
                    None,
                    None,
                    None,
                );
                state.rescale();
                state.arrange();
            }
            WinitEvent::Input(event) => state.process_input_event(event),
            WinitEvent::Redraw => {
                let start = Instant::now();
                let size = state.backend.window_size();
                let view = state.chrome_view();
                let viewed = start.elapsed();
                let clear_color = state.settings.theme().clear_color();
                let mut frame = bench::Frame::default();
                {
                    let Ok((renderer, mut framebuffer)) = state.backend.bind() else {
                        tracing::warn!("the window can't be drawn to: frame skipped");
                        return;
                    };
                    let chrome = state.chrome.elements(renderer, view);
                    frame.view = viewed;
                    frame.elements = start.elapsed() - viewed;
                    frame.chrome = chrome.len();
                    // A frame that fails is drawn whole at the next redraw.
                    let drawn =
                        smithay::desktop::space::render_output::<_, chrome::ChromeElement, _, _>(
                            &output,
                            renderer,
                            &mut framebuffer,
                            1.0,
                            0,
                            [&state.space],
                            &chrome,
                            &mut damage_tracker,
                            clear_color,
                        );
                    frame.damage = drawn.ok().and_then(|r| r.damage).map_or(0, |damage| {
                        damage
                            .iter()
                            .map(|r| r.size.w as u64 * r.size.h as u64)
                            .sum()
                    });
                }
                // As above: the next redraw submits again.
                let _ = state.backend.submit(Some(&[Rectangle::from_size(size)]));
                let took = start.elapsed();
                if took > LAG_FRAME && lag_logged.is_none_or(|at| at.elapsed() > LAG_LOG_EVERY) {
                    tracing::warn!("a frame took {took:?} to draw (view {viewed:?})");
                    lag_logged = Some(Instant::now());
                } else if took > SLOW_FRAME {
                    tracing::debug!("frame took {took:?}");
                }
                if let Some(bench) = &mut bench {
                    frame.total = took;
                    bench.frame(frame, Instant::now());
                }

                // Under a still pointer, what it is over may have moved.
                if state.chrome.take_drawn_changed() {
                    state.rehover();
                }
                let elapsed = state.start_time.elapsed();
                for window in state.space.elements() {
                    window.send_frame(&output, elapsed, Some(Duration::ZERO), |_, _| {
                        Some(output.clone())
                    });
                }
                state.space.refresh();
                state.popups.cleanup();
                let _ = state.display_handle.flush_clients();
                state.backend.window().request_redraw();
            }
            WinitEvent::Focus(focused) => {
                state.notices.host_focused = focused;
                // What changed while gerdr was behind shows at once.
                if focused {
                    state.refresh_git();
                }
                // The key's release goes elsewhere now.
                if !focused {
                    state.stop_key_repeat();
                    state.release_held_keys();
                }
            }
            WinitEvent::CloseRequested => state.request_quit(),
        })?;

    // Notice children that exit before showing a window, and the folder picker closing.
    event_loop
        .handle()
        .insert_source(Timer::from_duration(REAP_INTERVAL), |_, _, state| {
            state.reap_children();
            state.place_booting();
            state.park_hidden();
            TimeoutAction::ToDuration(REAP_INTERVAL)
        })?;
    // Logs still written by programs running on are cut back now and then.
    event_loop
        .handle()
        .insert_source(Timer::from_duration(LOG_CUT_INTERVAL), |_, _, _| {
            let cut = std::thread::Builder::new().name("log cut".into());
            if let Err(err) = cut.spawn(panes::launch::cut_big_logs) {
                tracing::warn!("cutting big logs: {err}");
            }
            TimeoutAction::ToDuration(LOG_CUT_INTERVAL)
        })?;
    Ok(())
}

/// What runs once before the loop: take in `store` (as `loaded` read it),
/// the features and the config file's problems and machines, wait for the
/// system's look where it matters, start every watcher, and show the
/// project the command line asks for.
fn start(
    state: &mut Gerdr,
    store: projects::Store,
    loaded: projects::Loaded,
    system_theme: sys::system_theme::Reading,
    saved_machines: std::collections::BTreeMap<String, config::Addresses>,
    settings_problems: Vec<String>,
    args: Args,
) {
    // The first run turns the session gerdr used before projects into one.
    if let Some(share) = store.dock_share {
        state.doc_share = share.clamp(chrome::DOCK_SHARE_MIN, chrome::DOCK_SHARE_MAX);
    }
    state.projects = store;
    state.nav.restore_nav(&state.projects.nav);
    // Before the features, so each is seen as it is at start.
    if let Some(done) = state.feature_sender() {
        state.ai_work = ai_work::Live::start(&projects::data_dir(), done);
    }
    state.load_features();
    state.ai_work_backfill();
    state.look_for_sandbox_leftovers();
    if loaded == projects::Loaded::Migrated {
        state.projects.save();
    }
    state.settings_problems(&settings_problems, false);
    if let Some(problem) = problems::list().into_iter().find(|p| p.source == "store") {
        state.show_error(problem.text);
    }
    // Before the first terminals, which take the look's colours with them,
    // when the look follows the system; any other look can do without it.
    let system_theme = if state.settings.theme_mode == ThemeMode::System {
        if let Some(dark) = system_theme.wait() {
            state.settings.system_dark = dark;
        }
        None
    } else {
        Some(system_theme)
    };
    state.watch_inotify();
    state.watch_git();
    state.watch_records();
    state.watch_cursor_agents();
    state.watch_tasks();
    state.watch_machines(saved_machines);
    state.watch_web_control();
    state.watch_phone();
    state.notices.idle = sys::host_idle::HostIdle::new(state.backend.window());
    state.watch_web_pages();
    state.watch_ci();
    state.watch_pr_reviews();
    state.watch_issues();
    if state.settings.notify {
        state.connect_notifier();
    }
    state.watch_settings();
    state.start_services();
    state.watch_system_theme(system_theme);
    state.watch_zoxide();
    state.watch_listed_models();
    state.watch_profile_imports();
    state.watch_keyring();
    state.watch_installed_apps();
    state.start_project(args.project.as_deref(), args.folders);
}

/// What gerdr does once the loop ends: keep the frecency, close the
/// windows, and end the kept apps' client, the children, the X11 bridge
/// and the folder picker.
fn shut_down(mut state: Gerdr, event_loop: &mut EventLoop<'static, Gerdr>) {
    state.launcher.frecency.save();
    state.close_windows(event_loop);
    state.detach_keeper();
    state.kill_children();
    state.x11.stop();
    if let Some((mut picker, _)) = state.overlays.picker.take() {
        let _ = picker.kill();
    }
}

/// The folder of a `zed -n <folder>` command, as `shell_quote` writes it,
/// when it is one.
fn zed_n_folder(command: &str) -> Option<&Path> {
    let word = command.strip_prefix("zed -n ")?;
    let folder = word
        .strip_prefix('\'')
        .and_then(|w| w.strip_suffix('\''))
        .unwrap_or(word);
    let dir = Path::new(folder);
    (crate::panes::desktop::shell_quote(folder) == word && dir.is_dir()).then_some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zed_on_one_folder_is_told_by_its_command() {
        let tmp = std::env::temp_dir();
        let plain = format!("zed -n {}", tmp.display());
        assert_eq!(zed_n_folder(&plain), Some(tmp.as_path()));
        let spaced = tmp.join("a b");
        std::fs::create_dir_all(&spaced).unwrap();
        let quoted = format!(
            "zed -n {}",
            crate::panes::desktop::shell_quote(&spaced.to_string_lossy())
        );
        assert_eq!(zed_n_folder(&quoted), Some(spaced.as_path()));
        let _ = std::fs::remove_dir(&spaced);
        // A file, two folders, flags or another program aren't.
        assert_eq!(zed_n_folder("zed -n /etc/hostname"), None);
        assert_eq!(zed_n_folder("zed -n /tmp /etc"), None);
        assert_eq!(zed_n_folder("zed --user-data-dir /tmp -n /tmp"), None);
        assert_eq!(zed_n_folder("code -n /tmp"), None);
    }

    #[test]
    fn settings_resolve_the_look_by_what_the_system_prefers() {
        let mut settings = state::Settings {
            system_dark: true,
            ..Default::default()
        };
        assert_eq!(settings.theme(), Theme::Dark);
        settings.system_dark = false;
        assert_eq!(settings.theme(), Theme::Light);
        settings.theme_mode = ThemeMode::Dark;
        assert_eq!(settings.theme(), Theme::Dark);
        assert_eq!(
            settings.tab_strip_height(),
            chrome::tab_strip_height(settings.density)
        );
    }

    #[test]
    fn a_session_restores_only_a_moment_after_its_server_came_back() {
        let mut session = state::Session::default();
        assert!(!session.restoring());
        session.restored_at = Some(Instant::now());
        assert!(session.restoring());
        session.restored_at = Instant::now().checked_sub(RESTORE_PROTECT);
        assert!(!session.restoring());
    }

    #[test]
    fn a_session_pokes_its_poller_when_it_has_one() {
        let mut session = state::Session::default();
        session.poke_herdr();
        let (tx, rx) = std::sync::mpsc::channel();
        session.poke = Some(tx);
        session.poke_herdr();
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn no_old_zed_runs_once_its_wait_is_over() {
        let mut procs = state::Procs::default();
        assert!(!procs.old_zed_running());
        // A group no process leads.
        procs.old_zed = vec![i32::MAX];
        assert!(!procs.old_zed_running());
        assert!(procs.old_zed.is_empty());
    }

    #[test]
    fn the_keys_of_an_action_name_the_prefix_first() {
        let keys = state::KeyState::default();
        let quit = keys.action_keys(Action::Quit).expect("quit has a key");
        assert!(quit.starts_with(&keys.keymap.help().prefix), "{quit}");
    }

    #[test]
    fn a_tab_is_parked_once_hidden_for_a_while() {
        let start = Instant::now();
        let mut tab = Tab::default();
        // First seen hidden: the wait starts then.
        assert!(!tab.park_due(false, start));
        assert!(!tab.park_due(false, start + PARK_AFTER / 2));
        // Shown, the wait starts over from there.
        assert!(!tab.park_due(true, start + PARK_AFTER / 2));
        assert!(!tab.park_due(false, start + PARK_AFTER));
        assert!(tab.park_due(false, start + PARK_AFTER * 3 / 2));
        // A shown tab never is.
        assert!(!tab.park_due(true, start + PARK_AFTER * 10));
    }

    #[test]
    fn only_a_launched_app_waits_for_a_window_from_the_x11_bridge() {
        let launched = || {
            let mut e = Expected::new(Some(1), "", 1, true);
            e.app_command = Some("xeyes".to_owned());
            e
        };
        assert!(launched().waits_for_x11_window());
        assert!(launched().is_launched_app());
        let mut queued = launched();
        queued.pid = None;
        assert!(!queued.waits_for_x11_window());
        let mut gone = launched();
        gone.exited = Some(Instant::now());
        assert!(!gone.waits_for_x11_window());
        let mut shared = launched();
        shared.app_id = "zed".to_owned();
        assert!(!shared.waits_for_x11_window());
        let mut kept = launched();
        kept.kept = true;
        assert!(!kept.waits_for_x11_window());
        let mut other = launched();
        other.window_of = Some(("xeyes".to_owned(), "eyes".to_owned()));
        assert!(!other.waits_for_x11_window());
    }

    #[test]
    fn the_prefix_works_over_a_panel_as_input_has_it() {
        // Over a panel: gerdr's own keys, the panels' keys, and its own
        // key closing it.
        assert!(prefix_works(Overlay::Repos, Action::Repos));
        assert!(prefix_works(Overlay::Repos, Action::Inbox));
        assert!(prefix_works(Overlay::Repos, Action::Quit));
        assert!(!prefix_works(Overlay::Repos, Action::NewTab));
        assert!(prefix_works(Overlay::Switcher, Action::Switcher));
        assert!(!prefix_works(Overlay::Switcher, Action::PaneMenu));
        // Over the welcome screen less, over a dialog nothing.
        assert!(prefix_works(Overlay::Welcome, Action::ToggleTheme));
        assert!(!prefix_works(Overlay::Welcome, Action::Repos));
        assert!(!prefix_works(Overlay::Quit, Action::Quit));
    }

    /// A tab laid out 1 | (2 over 3), with no windows.
    fn three_panes() -> Tab {
        let mut layout = Node::Leaf(1);
        assert!(layout.split(1, 2, Dir::Right, 0.5));
        assert!(layout.split(2, 3, Dir::Down, 0.5));
        Tab {
            layout: Some(layout),
            ..Default::default()
        }
    }

    #[test]
    fn a_zoomed_pane_fills_its_tab_until_it_unzooms() {
        let area = Rectangle::new((10, 20).into(), (800, 600).into());
        let mut tab = three_panes();
        let laid_out = tab.rects(area);
        assert_eq!(tab.bar_zoom(2), Some(false));
        tab.toggle_zoom(2);
        assert_eq!(tab.zoomed(), Some(2));
        assert_eq!(tab.rects(area), [(2, area)]);
        // Under the zoom, the layout stays as it was.
        assert_eq!(tab.layout_rects(area), laid_out);
        assert_eq!(
            (tab.bar_zoom(2), tab.bar_zoom(1)),
            (Some(true), Some(false))
        );
        // Zooming another pane moves the zoom; zooming it again ends it.
        tab.toggle_zoom(3);
        assert_eq!(tab.zoomed(), Some(3));
        tab.toggle_zoom(3);
        assert_eq!(tab.zoomed(), None);
        assert_eq!(tab.rects(area), laid_out);
        // No such pane: nothing to zoom.
        tab.toggle_zoom(9);
        assert_eq!(tab.zoomed(), None);
    }

    #[test]
    fn a_change_to_the_layout_ends_the_zoom() {
        let changes: [fn(&mut Option<Node>); 4] = [
            |l| assert!(l.as_mut().unwrap().split(1, 4, Dir::Down, 0.5)),
            |l| assert!(l.as_mut().unwrap().swap(1, 3)),
            |l| assert!(l.as_mut().unwrap().flip(2)),
            |l| {
                panes::layout::remove(l, 3);
            },
        ];
        for change in changes {
            let mut tab = three_panes();
            tab.toggle_zoom(1);
            change(&mut tab.layout);
            assert_eq!(tab.zoomed(), None);
        }
    }

    #[test]
    fn a_pane_alone_has_nothing_to_zoom_over() {
        let mut tab = Tab {
            layout: Some(Node::Leaf(1)),
            ..Default::default()
        };
        assert_eq!(tab.bar_zoom(1), None);
        tab.toggle_zoom(1);
        assert_eq!(tab.zoomed(), None);
    }

    fn herdr_leaf(id: &str) -> SavedNode {
        SavedNode::Leaf(SavedLeaf::Herdr {
            pane_id: id.into(),
            chat: false,
        })
    }

    fn split(first: SavedNode, second: SavedNode) -> SavedNode {
        SavedNode::Split {
            dir: Dir::Down,
            ratio: 0.7,
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    fn app(command: &str) -> SavedNode {
        SavedNode::Leaf(SavedLeaf::App {
            command: command.into(),
        })
    }

    fn record(pane_id: &str, tab: usize, index: usize, command: Option<&str>) -> PaneRecord {
        PaneRecord {
            pane_id: pane_id.into(),
            tab,
            index,
            command: command.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn restores_terminals_zed_and_apps_in_place() {
        let saved = split(
            SavedNode::Leaf(SavedLeaf::Zed),
            split(herdr_leaf("w1:p1"), app("firefox")),
        );
        let ids = HashMap::from([("w1:p1".to_owned(), 7)]);
        let mut next = 10;
        let restored = restore_tab(&saved, &ids, &mut next);
        assert_eq!(restored.zed, [11]);
        assert_eq!(restored.apps, [(12, "firefox".to_owned())]);
        assert_eq!(next, 12);
        assert_eq!(restored.layout.unwrap().leaves(), [11, 7, 12]);
    }

    #[test]
    fn restores_other_windows_of_kept_apps_by_title() {
        let window = SavedNode::Leaf(SavedLeaf::Window {
            command: "cursor".into(),
            title: "ao-app - Cursor".into(),
        });
        let saved = split(app("cursor"), window);
        let mut next = 0;
        let restored = restore_tab(&saved, &HashMap::new(), &mut next);
        assert_eq!(restored.apps, [(1, "cursor".to_owned())]);
        assert_eq!(
            restored.windows,
            [(2, "cursor".to_owned(), "ao-app - Cursor".to_owned())]
        );
        assert_eq!(restored.layout.unwrap().leaves(), [1, 2]);
    }

    #[test]
    fn a_pane_saved_as_a_chat_comes_back_as_one() {
        let chat = SavedNode::Leaf(SavedLeaf::Herdr {
            pane_id: "w1:p2".into(),
            chat: true,
        });
        let saved = split(herdr_leaf("w1:p1"), chat);
        let ids = HashMap::from([("w1:p1".to_owned(), 3), ("w1:p2".to_owned(), 4)]);
        let restored = restore_tab(&saved, &ids, &mut 0);
        assert_eq!(restored.chats, [4]);
        // Saved before chats, a leaf reads as a terminal's screen.
        let old: SavedLeaf = serde_json::from_str(r#"{"kind":"herdr","pane_id":"w1:p1"}"#).unwrap();
        assert_eq!(
            old,
            SavedLeaf::Herdr {
                pane_id: "w1:p1".into(),
                chat: false
            }
        );
        let json = serde_json::to_string(&old).unwrap();
        assert!(!json.contains("chat"), "{json}");
    }

    #[test]
    fn a_terminal_that_is_gone_leaves_its_space_to_its_sibling() {
        let saved = split(herdr_leaf("w1:p1"), herdr_leaf("w1:p2"));
        let ids = HashMap::from([("w1:p2".to_owned(), 3)]);
        let mut next = 0;
        let restored = restore_tab(&saved, &ids, &mut next);
        assert_eq!(restored.layout.unwrap().leaves(), [3]);
        assert_eq!(next, 0);
    }

    #[test]
    fn a_saved_tab_matches_only_the_same_panes() {
        let saved = split(herdr_leaf("w1:p1"), split(herdr_leaf("w1:p2"), app("x")));
        assert!(same_panes(&saved, &HashSet::from(["w1:p2", "w1:p1"])));
        assert!(!same_panes(&saved, &HashSet::from(["w1:p1"])));
        assert!(!same_panes(
            &saved,
            &HashSet::from(["w1:p1", "w1:p2", "w1:p3"])
        ));
        assert_eq!(saved_apps(&saved), ["x"]);
    }

    #[test]
    fn leaves_are_named_by_what_fills_them() {
        let pane = panes::herdr::PaneInfo {
            pane_id: "w1:p4".into(),
            terminal_id: "t".into(),
            workspace_id: "w1".into(),
            tab_id: "w1:t1".into(),
            cwd: None,
        };
        assert_eq!(
            saved_leaf(Some(&pane), None, false, true),
            Some(SavedLeaf::Herdr {
                pane_id: "w1:p4".into(),
                chat: true,
            })
        );
        assert_eq!(
            saved_leaf(None, Some("zathura"), false, false),
            Some(SavedLeaf::App {
                command: "zathura".into()
            })
        );
        assert_eq!(saved_leaf(None, None, true, false), Some(SavedLeaf::Zed));
        assert_eq!(saved_leaf(None, None, false, false), None);
    }

    #[test]
    fn pane_records_are_found_by_id_then_by_place() {
        let records = [
            record("w1:p1", 0, 0, Some("make run")),
            record("w1:p2", 0, 1, Some("celery worker")),
        ];
        let live = HashSet::from(["w1:p9", "w1:p2"]);
        let found = |id, tab, index| {
            find_pane_record(&records, id, tab, index, &live).map(|r| r.pane_id.as_str())
        };
        assert_eq!(found("w1:p2", 5, 5), Some("w1:p2"));
        // Its id is gone: the record at its place, unless a live pane owns it.
        assert_eq!(found("w1:p9", 0, 0), Some("w1:p1"));
        assert_eq!(found("w1:p9", 0, 1), None);
        assert_eq!(found("w1:p9", 1, 0), None);
    }

    fn captured(command: &str) -> projects::Captured {
        projects::Captured {
            command: command.into(),
            cwd: Some("/src/app".into()),
            env: vec![("MISE_NODE_VERSION".into(), "20".into())],
        }
    }

    #[test]
    fn commands_are_kept_until_forgotten() {
        let mut records = Vec::new();
        assert!(!note_pane(&mut records, "w1:p1", (0, 0), Note::Clear));
        assert!(!note_pane(&mut records, "w1:p1", (0, 0), Note::Keep));
        assert!(records.is_empty());

        let busy = Note::Set(captured("npm run dev"));
        assert!(note_pane(&mut records, "w1:p1", (1, 2), busy.clone()));
        assert_eq!(records[0].command.as_deref(), Some("npm run dev"));
        assert_eq!(records[0].cwd, Some("/src/app".into()));
        assert_eq!((records[0].tab, records[0].index), (1, 2));
        assert!(!note_pane(&mut records, "w1:p1", (1, 2), busy));

        // Filled only if empty.
        let fill = Note::Fill(captured("gunicorn: master"));
        assert!(!note_pane(&mut records, "w1:p1", (1, 2), fill.clone()));
        assert_eq!(records[0].command.as_deref(), Some("npm run dev"));

        // Idle for a moment: kept, though its place is followed.
        assert!(note_pane(&mut records, "w1:p1", (0, 0), Note::Keep));
        assert_eq!(records[0].command.as_deref(), Some("npm run dev"));

        records[0].skip.push("npm run dev".into());
        assert!(note_pane(&mut records, "w1:p1", (0, 0), Note::Clear));
        assert_eq!(records[0].command, None);
        assert_eq!(records[0].cwd, None);
        assert!(records[0].env.is_empty());
        assert_eq!(records[0].skip, ["npm run dev"]);

        assert!(note_pane(&mut records, "w1:p1", (0, 0), fill));
        assert_eq!(records[0].command.as_deref(), Some("gunicorn: master"));
        assert!(note_pane(
            &mut records,
            "w1:p2",
            (0, 1),
            Note::Fill(captured("x"))
        ));
        assert_eq!(records.len(), 2);
    }

    #[test]
    fn a_command_is_noted_once_per_process() {
        use projects::Foreground::{Busy, Idle, Untracked};
        let busy = |pid, command: &str| {
            Some(Busy {
                pid,
                captured: captured(command),
            })
        };
        // herdr couldn't tell: nothing changes, the leader is kept.
        assert_eq!(leader_note(None, Some(7), true), (Note::Keep, Some(7)));
        // Idle: forgotten only once idle for long.
        assert_eq!(leader_note(Some(Idle), Some(7), false), (Note::Keep, None));
        assert_eq!(leader_note(Some(Idle), Some(7), true), (Note::Clear, None));
        // A new process: noted.
        assert_eq!(
            leader_note(busy(8, "gunicorn app.wsgi"), Some(7), false),
            (Note::Set(captured("gunicorn app.wsgi")), Some(8))
        );
        // The same one again: only if nothing was noted.
        assert_eq!(
            leader_note(busy(8, "gunicorn app.wsgi"), Some(8), false),
            (Note::Fill(captured("gunicorn app.wsgi")), Some(8))
        );
        // It rewrote its command line: what was noted of it stays.
        let rewritten = Some(Untracked {
            pid: 8,
            denied: false,
        });
        assert_eq!(
            leader_note(rewritten.clone(), Some(8), false),
            (Note::Keep, Some(8))
        );
        // Unreadable from the start: whatever was noted stays.
        assert_eq!(
            leader_note(rewritten, Some(7), false),
            (Note::Keep, Some(8))
        );
        // Another program, never run again: what ran before is gone.
        let editor = Some(Untracked {
            pid: 9,
            denied: true,
        });
        assert_eq!(
            leader_note(editor.clone(), Some(8), false),
            (Note::Clear, Some(9))
        );
        assert_eq!(leader_note(editor, Some(9), false), (Note::Keep, Some(9)));
    }

    #[test]
    fn project_detail_names_the_common_folder() {
        let home = Path::new("/home/me");
        let detail = |dirs: &[&str]| {
            let dirs: Vec<&Path> = dirs.iter().map(Path::new).collect();
            project_detail(&dirs, Some(home))
        };
        assert_eq!(detail(&[]), "empty");
        assert_eq!(detail(&["/home/me/Work/aft"]), "1 workspace · ~/Work/aft");
        let aft = [
            "/home/me/Work/aft/api",
            "/home/me/Work/aft/app",
            "/home/me/Work/aft/api/sub",
        ];
        assert_eq!(detail(&aft), "3 workspaces · ~/Work/aft");
        assert_eq!(detail(&["/home/me/a", "/home/me/b"]), "2 workspaces · ~");
        assert_eq!(detail(&["/srv/a", "/opt/b"]), "2 workspaces");
        assert_eq!(detail(&["/srv/a", "/srv/b"]), "2 workspaces · /srv");
    }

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
