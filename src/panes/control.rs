//! Restarting and stopping what runs in a terminal pane, from the bar over
//! it (see `chrome::pane_bar_rects`) or the keys (`restart-pane`,
//! `stop-pane`).
//!
//! Stopping presses Ctrl+C in the pane; if what runs there is still there
//! a while later, its process group gets SIGTERM, then SIGKILL. Restarting
//! stops it the same way, then, once the shell is back at its prompt, types
//! in the pane's last command again, in the folder and with the venv and
//! `mise` versions it ran with. That works after the command exited too:
//! each pane's last command is remembered (in memory only) apart from what
//! is saved to run again after a reboot, which is forgotten once the shell
//! has been idle a while. Programs never run again (see `projects::DENY`)
//! don't take its place.
//!
//! The steps run on a thread of their own per pane, asking herdr how the
//! pane is every `POLL`; they report back over a channel to the event loop.
//!
//! Every pane has its bar, always, along its top: its window starts under
//! it (see `chrome::pane_bar_rects`), so the bar covers nothing of it. A
//! terminal's says what runs in it; an app's window has its title, a web
//! page its address and where the page can go. Every bar is there to drag
//! the pane by (see `pane_drag`), for its menu, and to zoom and close the
//! pane.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use calloop::{
    channel,
    timer::{TimeoutAction, Timer},
};

use crate::{
    Action, Gerdr, Pane, Tab,
    agents::cli,
    chrome::{self, BarButton, BarButtons, BarHit, BarStatus, Help, PaneBarView, Rect},
    geometry::{Logical, Point, Rectangle},
    panes::herdr::{AgentStatus, Herdr, PaneInfo, PaneState, Process, ProcessInfo},
    panes::layout::Dir,
    panes::prepare::{self, Plan, Prep, Shell, Step, Tools},
    panes::web_control::WebStep,
    projects::{
        Captured, Foreground, VenvSetting,
        reboot::{Reboot, after_reboot},
    },
    ui::menu::{MenuAction, MenuItem, MenuSpec},
    ui::toast::Level,
    ui::tooltip::Tooltip,
};

/// How often a pane is asked about while it is stopped.
const POLL: Duration = Duration::from_millis(150);
/// How long what runs in a pane has after Ctrl+C, before SIGTERM; then
/// after SIGTERM, before SIGKILL; then after SIGKILL, before giving up.
const INTERRUPT_GRACE: Duration = Duration::from_secs(3);
const TERM_GRACE: Duration = Duration::from_secs(2);
const KILL_GRACE: Duration = Duration::from_secs(1);
/// How long a job may take in all: a shell that never comes back to its
/// prompt (one still starting, say) isn't waited for forever.
const JOB_DEADLINE: Duration = Duration::from_secs(15);
/// How long a restarted pane's bar still says so: until herdr shows the
/// command running again.
const SETTLE: Duration = Duration::from_millis(1500);

/// How long a command must run to count as a service: one restarting a
/// workspace runs again after it exited (crashed, say).
pub const LONG_RUN: Duration = Duration::from_secs(60);

/// A pane's last command, and the process that ran it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remembered {
    /// 0 while no process has run it yet (see `Remembered::service`).
    pub pid: i32,
    pub captured: Captured,
    /// When its process was first seen.
    pub since: Instant,
    /// Whether it is a service: it ran for `LONG_RUN`, or gerdr ran it
    /// again (after a reboot, or restarting its workspace), or it is the
    /// same command as a service before it in the pane (one restarted
    /// after a crash may crash again before it has run long).
    pub long: bool,
}

impl Remembered {
    /// `captured`, a service about to be run again in its pane.
    pub fn service(captured: Captured, now: Instant) -> Self {
        Self {
            pid: 0,
            captured,
            since: now,
            long: true,
        }
    }
}

/// Bring the last command of herdr pane `pane_id` (in folder `pane_cwd`) up
/// to date with what runs in it at `now`: a new command takes the place of
/// the last, once per process (some rewrite their command line once
/// running). An idle shell, a program never run again or one whose command
/// line can't be read back keeps it.
pub fn remember(
    memory: &mut HashMap<String, Remembered>,
    pane_id: &str,
    foreground: Option<&Foreground>,
    pane_cwd: Option<&Path>,
    now: Instant,
) {
    let Some(Foreground::Busy { pid, captured }) = foreground else {
        return;
    };
    // An editor or a pager in front of it keeps it, as a program never run
    // again does.
    if !crate::projects::reboot::is_last_command(&captured.command) {
        return;
    }
    if let Some(r) = memory.get_mut(pane_id).filter(|r| r.pid == *pid) {
        r.long |= now.duration_since(r.since) >= LONG_RUN;
        return;
    }
    let mut captured = captured.clone();
    // Always where it ran: the shell may have moved since.
    captured.cwd = captured.cwd.or_else(|| pane_cwd.map(Path::to_path_buf));
    let long = memory
        .get(pane_id)
        .is_some_and(|r| r.long && r.captured.command == captured.command);
    memory.insert(
        pane_id.to_owned(),
        Remembered {
            pid: *pid,
            captured,
            since: now,
            long,
        },
    );
}

/// What to type in pane `pane_id` to run `captured` again: back to its
/// folder, its `mise` versions and its venv (if it ran in one), then it.
pub fn restart_prep(pane_id: &str, captured: &Captured) -> Prep {
    let dir = captured.cwd.clone().unwrap_or_default();
    let in_venv = captured.env.iter().any(|(key, _)| key == "VIRTUAL_ENV");
    Prep {
        pane_id: pane_id.to_owned(),
        pane_cwd: dir.clone(),
        ws_dir: dir,
        venv: if in_venv {
            VenvSetting::Auto
        } else {
            VenvSetting::Off
        },
        captured_env: captured.env.clone(),
        cd: captured.cwd.clone(),
        command: Some(captured.command.clone()),
    }
}

/// How a pane is, as a job sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Its shell is at its prompt.
    Prompt,
    /// Its shell isn't there yet.
    Starting,
    /// Something runs in it, in this process group.
    Running(i32),
    Gone,
}

/// How pane is, from what herdr says of it.
pub fn seen(info: &Result<ProcessInfo, String>) -> Seen {
    match prepare::step(info) {
        Step::Send => Seen::Prompt,
        Step::Wait => Seen::Starting,
        Step::Drop => Seen::Gone,
        Step::Busy => match info {
            Ok(ProcessInfo {
                foreground_process_group_id: Some(group),
                ..
            }) => Seen::Running(*group),
            _ => Seen::Starting,
        },
    }
}

/// How hard a job has asked what runs in a pane to end, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// Ctrl+C.
    Interrupt,
    /// SIGTERM.
    Terminate,
    /// SIGKILL.
    Kill,
}

/// What a job does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Wait,
    /// Ask process group `.1` harder.
    Signal(Phase, i32),
    /// Type the command in again.
    Rerun,
    Done,
    /// It wouldn't end.
    GaveUp,
}

/// What a job does next, seeing the pane as `seen`, having last sent
/// `sent` (and how long ago), and whether it runs the command again.
pub fn next(seen: Seen, sent: Option<(Phase, Duration)>, rerun: bool) -> Next {
    match seen {
        Seen::Gone => Next::Done,
        Seen::Prompt if rerun => Next::Rerun,
        Seen::Prompt => Next::Done,
        Seen::Starting => Next::Wait,
        Seen::Running(group) => match sent {
            None => Next::Signal(Phase::Interrupt, group),
            Some((Phase::Interrupt, since)) if since >= INTERRUPT_GRACE => {
                Next::Signal(Phase::Terminate, group)
            }
            Some((Phase::Terminate, since)) if since >= TERM_GRACE => {
                Next::Signal(Phase::Kill, group)
            }
            Some((Phase::Kill, since)) if since >= KILL_GRACE => Next::GaveUp,
            Some(_) => Next::Wait,
        },
    }
}

/// How a job ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stopped,
    /// The command was typed in again.
    Restarted,
    /// The pane went away.
    Gone,
    /// What ran wouldn't end.
    GaveUp,
    /// The command couldn't be typed in again.
    Failed,
}

/// What a job reports, by herdr pane id.
#[derive(Debug)]
pub enum JobEvent {
    Phase(String, Phase),
    Finished(String, Outcome),
}

/// A pane being stopped or restarted.
#[derive(Debug)]
pub struct Job {
    /// Whether the command runs again once stopped: the other button flips
    /// it while the job runs.
    pub rerun: Arc<AtomicBool>,
    /// Whether there's a command to run again.
    pub can_rerun: bool,
    /// What it stops, for the bar and the notices.
    pub command: String,
    /// The last step taken.
    pub phase: Option<Phase>,
    /// When the command was typed in again.
    pub restarted: Option<Instant>,
}

/// What a pane's bar shows: see `PaneBarView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarContent {
    pub label: String,
    pub note: Option<&'static str>,
    pub status: BarStatus,
    /// Run again: a terminal's command, or a web page loaded again.
    pub can_restart: bool,
    pub can_stop: bool,
    /// A web page's history goes back, or forward, from where it is.
    pub can_back: bool,
    pub can_forward: bool,
    pub buttons: BarButtons,
    /// The workspace's other tabs, by index, with their titles: where the
    /// menu can move the pane. Only the menu fills it in.
    pub other_tabs: Vec<(usize, String)>,
    /// How many panes share the pane's tab. Only the menu fills it in.
    pub pane_count: usize,
    /// The pane fills its tab, zoomed. Only the menu fills it in.
    pub zoomed: bool,
}

/// Whether a pane holds an agent: herdr `seen` one in it, or its saved
/// `command` starts one, which also tells of an agent that has exited.
fn holds_agent(seen: bool, command: &str, config: &BTreeMap<String, String>) -> bool {
    seen || cli::runs_agent(command, config)
}

/// How a bar stands with `agent`, where herdr sees one, in its pane: the
/// agent's process runs between prompts too, so it is only `Running` at work.
fn status_with_agent(status: BarStatus, agent: Option<AgentStatus>) -> BarStatus {
    match (status, agent) {
        (BarStatus::Running, Some(agent)) if agent != AgentStatus::Working => {
            BarStatus::Agent(agent)
        }
        _ => status,
    }
}

/// The process leading what runs in a pane, if not its shell.
fn running_leader(info: &ProcessInfo) -> Option<&Process> {
    let group = info.foreground_process_group_id?;
    if Some(group) == info.shell_pid {
        return None;
    }
    let leader = info
        .foreground_processes
        .iter()
        .find(|p| p.pid == group)
        .or(info.foreground_processes.first())?;
    (!prepare::is_interactive_shell(leader)).then_some(leader)
}

/// What `job`'s bar says it is doing, `rerun` as last loaded.
fn phase_label(job: &Job, rerun: bool) -> &'static str {
    match (job.restarted.is_some(), rerun, job.phase) {
        (true, ..) => "restarting…",
        (false, _, Some(Phase::Terminate)) => "terminating…",
        (false, _, Some(Phase::Kill)) => "killing…",
        (false, true, _) => "restarting…",
        (false, false, _) => "stopping…",
    }
}

/// What the bar of a pane shows, given what runs in it (`process`, as herdr
/// last said), its last command and the job stopping it, if any.
pub fn bar_content(
    process: Option<&ProcessInfo>,
    remembered: Option<&Remembered>,
    job: Option<&Job>,
) -> BarContent {
    if let Some(job) = job {
        let rerun = job.rerun.load(Ordering::Relaxed);
        let settling = job.restarted.is_some();
        return BarContent {
            label: job.command.clone(),
            note: Some(phase_label(job, rerun)),
            status: BarStatus::Working,
            can_restart: !settling && !rerun && job.can_rerun,
            can_stop: !settling && rerun,
            can_back: false,
            can_forward: false,
            buttons: BarButtons::Terminal,
            other_tabs: Vec::new(),
            pane_count: 0,
            zoomed: false,
        };
    }
    if let Some(leader) = process.and_then(running_leader) {
        return BarContent {
            label: chrome::command_line(&leader.cmdline).unwrap_or_else(|| leader.name.clone()),
            note: None,
            status: BarStatus::Running,
            // Only what it remembers: the leader may be a program never run
            // again, run in front of the last command.
            can_restart: remembered.is_some_and(|r| r.pid == leader.pid),
            can_stop: true,
            can_back: false,
            can_forward: false,
            buttons: BarButtons::Terminal,
            other_tabs: Vec::new(),
            pane_count: 0,
            zoomed: false,
        };
    }
    if let Some(remembered) = remembered {
        let command = &remembered.captured.command;
        return BarContent {
            label: chrome::command_line(command).unwrap_or_else(|| command.clone()),
            note: Some("exited"),
            status: BarStatus::Exited,
            can_restart: true,
            can_stop: false,
            can_back: false,
            can_forward: false,
            buttons: BarButtons::Terminal,
            other_tabs: Vec::new(),
            pane_count: 0,
            zoomed: false,
        };
    }
    let shell = process
        .and_then(|info| info.foreground_processes.first())
        .map_or("shell", |p| p.name.trim_start_matches('-'));
    BarContent {
        label: shell.to_owned(),
        note: None,
        status: BarStatus::Idle,
        can_restart: false,
        can_stop: false,
        can_back: false,
        can_forward: false,
        buttons: BarButtons::Terminal,
        other_tabs: Vec::new(),
        pane_count: 0,
        zoomed: false,
    }
}

/// What the bar over an app's window (`pane`) shows: its title, and
/// nothing running in it to restart or stop.
fn app_bar_content(pane: &Pane) -> BarContent {
    BarContent {
        label: crate::window_title(&pane.window)
            .filter(|title| !title.trim().is_empty())
            .or_else(|| pane.app_command.clone())
            .unwrap_or_else(|| "app".to_owned()),
        note: None,
        status: BarStatus::Idle,
        can_restart: false,
        can_stop: false,
        can_back: false,
        can_forward: false,
        buttons: BarButtons::None,
        other_tabs: Vec::new(),
        pane_count: 0,
        zoomed: false,
    }
}

/// How long a press on a web pane's Reload is held to open its menu.
const RELOAD_HOLD: Duration = Duration::from_millis(500);

/// The address of the web page `pane` shows, if it shows one.
fn web_page(pane: &Pane) -> Option<&str> {
    let url = pane.app_command.as_deref()?;
    (pane.herdr.is_none() && crate::is_web_link(url)).then_some(url)
}

/// The key for one of the bar's actions, as the help lists it: the first
/// that runs `action`.
fn hint_for(help: &Help, action: Action) -> Option<String> {
    help.key_of(action, 0)
}

/// Why `button` can't be pressed on a bar showing `content`, if it can't.
pub fn button_unavailable(button: BarButton, content: &BarContent) -> Option<&'static str> {
    let web = matches!(content.buttons, BarButtons::Web { .. });
    // A web page's reload is there whenever the extension follows it.
    let follows = content.can_restart;
    match button {
        BarButton::Back | BarButton::Forward | BarButton::Reload if web && !follows => {
            Some("gerdr's browser extension doesn't follow this page")
        }
        BarButton::Back if !content.can_back => Some("nothing to go back to"),
        BarButton::Forward if !content.can_forward => Some("nothing to go forward to"),
        BarButton::Restart if !content.can_restart => Some(match content.status {
            BarStatus::Working => "it is being stopped",
            BarStatus::Running | BarStatus::Agent(_) => {
                "it wasn't started in this pane since gerdr started"
            }
            BarStatus::Idle | BarStatus::Exited => "nothing has run here to run again",
        }),
        BarButton::Stop if !content.can_stop => Some(match content.status {
            BarStatus::Working => "it is being restarted",
            _ => "nothing runs here",
        }),
        _ => None,
    }
}

/// What a bar's label says when the pointer rests on it at `rect`: all
/// of what runs, what it does after a reboot (`reboot`, when the pane
/// has a command for one), and what the pointer can do there.
pub fn label_tooltip(label: &str, rect: Rect, reboot: &Reboot) -> Tooltip {
    let word = match reboot {
        Reboot::Runs { .. } => Some("Runs again"),
        Reboot::Skipped(_) => Some("Won't run again"),
        Reboot::Extra(_) => Some("Doesn't start: not in the shared file (Port to shared adds it)"),
        Reboot::Nothing => None,
    };
    let mut fields: Vec<(String, String)> = word
        .map(|word| ("After a reboot".into(), word.into()))
        .into_iter()
        .collect();
    fields.extend([
        ("Drag".into(), "move the pane".into()),
        ("Double-click".into(), "zoom or unzoom".into()),
        ("Right-click".into(), "more".into()),
    ]);
    Tooltip::new(label, rect).fields(fields)
}

/// What a bar button says when the pointer rests on it at `rect`.
pub fn button_tooltip(button: BarButton, rect: Rect, help: &Help) -> Tooltip {
    let (text, what) = match button {
        BarButton::SendPrompt => ("Send the prompt", Some(Action::SendPrompt)),
        BarButton::Chat => ("Show as chat", Some(Action::ToggleChat)),
        BarButton::Screen => ("Show screen", Some(Action::ToggleChat)),
        BarButton::Scrollback => ("Select and copy", Some(Action::Scrollback)),
        BarButton::Restart => ("Restart", Some(Action::RestartPane)),
        BarButton::Stop => ("Stop", Some(Action::StopPane)),
        BarButton::Back => ("Back", None),
        BarButton::Forward => ("Forward", None),
        // The restart key loads a web page again.
        BarButton::Reload => ("Reload", Some(Action::RestartPane)),
        BarButton::CopyUrl => ("Copy URL", None),
        BarButton::Zoom => (
            "Zoom pane (or double-click the bar)",
            Some(Action::ZoomPane),
        ),
        BarButton::Unzoom => (
            "Unzoom pane (or double-click the bar)",
            Some(Action::ZoomPane),
        ),
        BarButton::Close => ("Close pane", Some(Action::ClosePane)),
    };
    let mut tip = Tooltip::new(text, rect);
    if button == BarButton::Reload {
        tip = tip.fields(vec![("Hold".into(), "reload without cache…".into())]);
    }
    match what.and_then(|what| hint_for(help, what)) {
        Some(key) => tip.key(&key),
        None => tip,
    }
}

/// The menu a right press at `at` on the bar of pane `id` (showing
/// `content`) opens: splits, moves to other tabs, then what runs in it or
/// where its web page goes.
/// A web pane's reload rows: again as it is, and past the browser's
/// cache, whose key is Chromium's own in the page.
fn reload_rows(id: u32, enabled: bool, help: &Help) -> [MenuItem; 2] {
    let reload = MenuItem::new("Reload", MenuAction::WebStep(id, WebStep::Reload));
    let reload = match hint_for(help, Action::RestartPane) {
        Some(key) => reload.hint(&key),
        None => reload,
    };
    [
        reload.enabled(enabled),
        MenuItem::new(
            "Reload without cache",
            MenuAction::WebStep(id, WebStep::HardReload),
        )
        .hint("Ctrl+Shift+R")
        .enabled(enabled),
    ]
}

pub fn bar_menu(at: Point<f64, Logical>, id: u32, content: &BarContent, help: &Help) -> MenuSpec {
    let item = |label: &str, action, what, enabled| {
        let item = MenuItem::new(label, action).enabled(enabled);
        match hint_for(help, what) {
            Some(key) => item.hint(&key),
            None => item,
        }
    };
    let mut items = vec![
        item(
            "Split right",
            MenuAction::SplitPane(id, Dir::Right),
            Action::Split(Dir::Right),
            true,
        ),
        item(
            "Split down",
            MenuAction::SplitPane(id, Dir::Down),
            Action::Split(Dir::Down),
            true,
        ),
        item(
            "Flip split",
            MenuAction::FlipPane(id),
            Action::FlipPane,
            content.pane_count > 1,
        ),
        item(
            if content.zoomed {
                "Unzoom pane"
            } else {
                "Zoom pane"
            },
            MenuAction::ZoomPane(id),
            Action::ZoomPane,
            content.pane_count > 1,
        ),
        item(
            "Move to new tab",
            MenuAction::PaneToTab(id, None),
            Action::PaneToNewTab,
            // Alone in its tab, it has a tab of its own already.
            content.pane_count > 1,
        ),
    ];
    items.extend(content.other_tabs.iter().map(|(t, title)| {
        MenuItem::new(
            &format!("Move to tab: {title}"),
            MenuAction::PaneToTab(id, Some(*t)),
        )
    }));
    match content.buttons {
        BarButtons::Web { .. } => {
            items.extend([
                MenuItem::new("Back", MenuAction::WebStep(id, WebStep::Back))
                    .enabled(content.can_back),
                MenuItem::new("Forward", MenuAction::WebStep(id, WebStep::Forward))
                    .enabled(content.can_forward),
            ]);
            items.extend(reload_rows(id, content.can_restart, help));
            items.push(MenuItem::new("Copy URL", MenuAction::CopyPaneUrl(id)));
        }
        buttons => items.extend(
            (buttons.buttons().contains(&BarButton::SendPrompt))
                .then(|| {
                    item(
                        "Send prompt",
                        MenuAction::SendPrompt(id),
                        Action::SendPrompt,
                        true,
                    )
                })
                .into_iter()
                .chain(match buttons {
                    BarButtons::Agent { chat, .. } => Some(item(
                        if chat { "Show screen" } else { "Show as chat" },
                        MenuAction::ToggleChat(id),
                        Action::ToggleChat,
                        true,
                    )),
                    _ => None,
                })
                .chain([
                    item(
                        "Select and copy",
                        MenuAction::Scrollback(id),
                        Action::Scrollback,
                        true,
                    ),
                    item(
                        "Restart",
                        MenuAction::RestartPane(id),
                        Action::RestartPane,
                        content.can_restart,
                    ),
                    item(
                        "Stop",
                        MenuAction::StopPane(id),
                        Action::StopPane,
                        content.can_stop,
                    ),
                ]),
        ),
    }
    items.push(item(
        "Close pane",
        MenuAction::ClosePane(id),
        Action::ClosePane,
        true,
    ));
    MenuSpec {
        anchor: Rectangle::new(at.to_i32_round(), (0, 0).into()),
        items,
    }
}

/// Stop what runs in herdr pane `pane_id`, on a thread of its own talking to
/// the server on `socket`, then type `line` in, written for the pane's
/// shell, if `rerun` says so by then.
/// Reports to `tx`.
fn spawn_job(
    socket: PathBuf,
    pane_id: String,
    line: Option<Plan>,
    rerun: Arc<AtomicBool>,
    tx: channel::Sender<JobEvent>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("pane job".into())
        .spawn(move || {
            let mut herdr = Herdr::on_socket(socket);
            let outcome = run_job(&mut herdr, &pane_id, line.as_ref(), &rerun, &tx);
            let _ = tx.send(JobEvent::Finished(pane_id, outcome));
        })
        .map(drop)
}

fn run_job(
    herdr: &mut Herdr,
    pane_id: &str,
    line: Option<&Plan>,
    rerun: &AtomicBool,
    tx: &channel::Sender<JobEvent>,
) -> Outcome {
    let started = Instant::now();
    let mut sent: Option<(Phase, Instant)> = None;
    loop {
        let info = herdr.process_info(pane_id);
        let seen = seen(&info);
        let rerun = line.is_some() && rerun.load(Ordering::Relaxed);
        match next(seen, sent.map(|(phase, at)| (phase, at.elapsed())), rerun) {
            Next::Wait => {}
            Next::Signal(phase, group) => {
                signal(herdr, pane_id, phase, group);
                sent = Some((phase, Instant::now()));
                let _ = tx.send(JobEvent::Phase(pane_id.to_owned(), phase));
            }
            Next::Rerun => {
                let shell = info.as_ref().map_or(Shell::Posix, prepare::shell_of);
                let Some(line) = line.and_then(|plan| plan.line(shell)) else {
                    tracing::debug!("pane {pane_id}: no line for {shell:?}, left stopped");
                    return Outcome::Stopped;
                };
                return match herdr.send_shell_line(pane_id, &line) {
                    Ok(()) => Outcome::Restarted,
                    Err(err) => {
                        tracing::warn!("restarting pane {pane_id}: {err}");
                        Outcome::Failed
                    }
                };
            }
            Next::Done if seen == Seen::Gone => return Outcome::Gone,
            Next::Done => return Outcome::Stopped,
            Next::GaveUp => return Outcome::GaveUp,
        }
        if started.elapsed() >= JOB_DEADLINE {
            return Outcome::GaveUp;
        }
        std::thread::sleep(POLL);
    }
}

/// Ask process group `group`, leading what runs in herdr pane `pane_id`, to
/// end as hard as `phase` says. Ctrl+C goes through the pane's terminal, as
/// if typed: it reaches programs that read raw keys too.
fn signal(herdr: &mut Herdr, pane_id: &str, phase: Phase, group: i32) {
    if phase == Phase::Interrupt {
        match herdr.send_keys(pane_id, &["ctrl+c"]) {
            Ok(()) => return,
            Err(err) => tracing::warn!("pressing Ctrl+C in pane {pane_id}: {err}"),
        }
    }
    use crate::sys::process::{Pid, Signal};
    let signal = match phase {
        Phase::Interrupt => Signal::Interrupt,
        Phase::Terminate => Signal::End,
        Phase::Kill => Signal::Kill,
    };
    // `seen` only gives a group that isn't the pane's shell's;
    // `signal_group` refuses gerdr's and init's, and a negative id (past
    // `i32::MAX` as a `u32`).
    let _ = crate::sys::process::signal_group(Pid(group as u32), signal);
}

impl Gerdr {
    /// What the bar of herdr pane `pane_id` shows.
    pub(crate) fn pane_bar_content(&self, pane_id: &str) -> BarContent {
        let pane = self.session.pane_state(pane_id);
        let mut content = bar_content(
            pane.and_then(|p| p.process.as_ref()),
            self.session.last_commands.get(pane_id),
            self.session.pane_jobs.get(pane_id),
        );
        let agent = pane.filter(|p| p.agent.is_some()).map(|p| p.agent_status);
        content.status = status_with_agent(content.status, agent);
        // A command's pane: its leader is the daemon's script.
        let project = self.project.as_deref();
        let run = project
            .and_then(|id| self.projects.project(id))
            .map(|p| &p.workflow.run);
        if let (Some(project), Some(run)) = (project, run)
            && let Some(command) =
                crate::projects::run_commands::console_command(project, run, &content.label)
        {
            content.label = command;
        }
        content
    }

    /// What runs in pane `id` of the active tab, as its bar says it, if
    /// a command runs there or is being stopped.
    pub fn running_in_pane(&self, id: u32) -> Option<String> {
        let pane = self.tab()?.panes.iter().find(|p| p.id == id)?;
        self.running_in(pane)
    }

    /// What runs in `pane`, as its bar says it, if a command runs there
    /// or is being stopped.
    pub fn running_in(&self, pane: &Pane) -> Option<String> {
        // Only a view: what runs is on the other machine, and stays there.
        if pane
            .herdr
            .as_ref()
            .is_some_and(|h| self.is_machine_view(&h.pane_id))
        {
            return None;
        }
        let content = self.pane_bar_of(pane);
        content.status.runs().then_some(content.label)
    }

    /// What the bar of `pane` shows: what runs in it, for a terminal;
    /// its address and where its page can go, for a web page the extension
    /// follows (one it doesn't can only have its address copied).
    fn pane_bar_of(&self, pane: &Pane) -> BarContent {
        if let Some(herdr) = &pane.herdr {
            let mut content = self.pane_bar_content(&herdr.pane_id);
            if self.waiting_stage(&herdr.pane_id).is_some() {
                content.buttons = BarButtons::Waiting;
                content.note = Some("waiting for its prompt");
            }
            if self.pane_paused(&herdr.pane_id) {
                content.note = Some("paused");
            }
            // Every agent herdr found, whoever started it (checklist X5).
            if self.chat_agent(&herdr.pane_id).is_some() {
                content.buttons = BarButtons::Agent {
                    chat: self.chat_shown(pane),
                    waiting: content.buttons == BarButtons::Waiting,
                };
            }
            return content;
        }
        let content = app_bar_content(pane);
        let Some(url) = web_page(pane) else {
            return content;
        };
        let follows = self.web.control.follows(pane.id);
        // Where the page couldn't say, the way is left open.
        let history = self.web.control.history(pane.id);
        let can_back = follows && history.back != Some(false);
        let can_forward = follows && history.forward != Some(false);
        BarContent {
            label: url.to_owned(),
            can_restart: follows,
            can_back,
            can_forward,
            // Back and forward only while there is somewhere to go.
            buttons: BarButtons::Web {
                history: can_back || can_forward,
            },
            ..content
        }
    }

    /// The bars over the active tab's panes.
    pub fn pane_bar_views(&self) -> Vec<PaneBarView> {
        let Some(tab) = self.tab() else {
            return Vec::new();
        };
        let focused = tab.focused_id();
        tab.shown_rects(self.content_rect())
            .into_iter()
            .filter_map(|(id, rect)| {
                let pane = tab.panes.iter().find(|p| p.id == id)?;
                let content = self.pane_bar_of(pane);
                // Over a chat: its name and where its agent stands, not the
                // command (its tooltip keeps that).
                let (label, standing, since) = match self.chat_head(pane) {
                    Some((label, standing, since)) => (label, standing, since),
                    None => (content.label, None, None),
                };
                // Asking the chat, the agent waits: herdr sees it at work.
                let status = match standing {
                    Some(chrome::Standing::Yours) => BarStatus::Agent(AgentStatus::Blocked),
                    _ => content.status,
                };
                Some(PaneBarView {
                    rect: chrome::pane_bar_rects(rect).0,
                    label,
                    note: content.note,
                    status,
                    can_restart: content.can_restart,
                    can_stop: content.can_stop,
                    can_back: content.can_back,
                    can_forward: content.can_forward,
                    buttons: content.buttons,
                    zoom: tab.bar_zoom(id),
                    focused: focused == Some(id),
                    hover: self
                        .ui
                        .hover
                        .pane_bar
                        .filter(|(hovered, _)| *hovered == id)
                        .map(|(_, button)| button),
                    standing,
                    since,
                })
            })
            .collect()
    }

    /// The pane of the active tab whose bar is at `pos`, as drawn, and
    /// what of it: one of its buttons, or its label, which is the rest of
    /// it.
    pub fn pane_bar_at(&self, pos: Point<f64, Logical>) -> Option<(u32, BarHit)> {
        let mut drawn = self.chrome.drawn().pane_bars.iter();
        let (bar, hit) = drawn.find_map(|bar| Some((bar.bar, bar.hit(pos)?)))?;
        let tab = self.tab()?;
        let (id, _) = (tab.shown_rects(self.content_rect()).into_iter())
            .find(|(_, rect)| chrome::pane_bar_rects(*rect).0 == bar)?;
        Some((id, hit))
    }

    /// Pane `id`'s bar in the active tab, as drawn.
    fn pane_bar_drawn(&self, id: u32) -> Option<&chrome::PaneBarDrawn> {
        let (_, rect) = (self.tab()?.shown_rects(self.content_rect()).into_iter())
            .find(|(pane, _)| *pane == id)?;
        let bar = chrome::pane_bar_rects(rect).0;
        (self.chrome.drawn().pane_bars.iter()).find(|drawn| drawn.bar == bar)
    }

    /// The zoomed pane of the active tab, and where the button floating
    /// over it to unzoom it is, if one is. Lays out: for the view (see
    /// `unzoom_drawn` for the pointer).
    pub fn unzoom_button(&self) -> Option<(u32, Rect)> {
        let tab = self.tab()?;
        let id = tab.zoomed()?;
        let (_, rect) = tab
            .shown_rects(self.content_rect())
            .into_iter()
            .find(|(pane, _)| *pane == id)?;
        Some((id, chrome::unzoom_button_rect(rect)?))
    }

    /// The zoomed pane of the active tab, and where the last frame drew
    /// the button unzooming it, if it did.
    fn unzoom_drawn(&self) -> Option<(u32, Rect)> {
        let rect = self.chrome.drawn().unzoom?;
        Some((self.tab()?.zoomed()?, rect))
    }

    /// The zoomed pane whose unzoom button is at `pos`, if it is.
    pub fn unzoom_button_at(&self, pos: Point<f64, Logical>) -> Option<u32> {
        self.unzoom_drawn()
            .filter(|(_, rect)| rect.to_f64().contains(pos))
            .map(|(id, _)| id)
    }

    /// The pane whose placeholder's button is at `pos`, as drawn, and
    /// which button, if one is.
    pub(crate) fn placeholder_drawn_at(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(u32, chrome::PlaceholderButton)> {
        let mut drawn = self.chrome.drawn().placeholders.iter();
        let (rect, hit) = drawn.find_map(|(rect, layout)| Some((*rect, layout.button_at(pos)?)))?;
        let tab = self.tab()?;
        (tab.expected_rects(self.content_rect()).into_iter())
            .find(|(_, at)| *at == rect)
            .map(|(expected, _)| (expected.pane, hit))
    }

    /// The pointer moved to `pos` over the app area with nothing open
    /// over it: the tooltip for the bar button or the unzoom button under
    /// it, if one is.
    pub(crate) fn pane_bar_motion(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        if let Some((_, rect)) = self
            .unzoom_drawn()
            .filter(|(_, rect)| rect.to_f64().contains(pos))
        {
            return Some(button_tooltip(
                BarButton::Unzoom,
                rect,
                &self.ui.keys.keymap.help(),
            ));
        }
        let (id, hit) = self.pane_bar_at(pos)?;
        let tab = self.tab()?;
        let pane = tab.panes.iter().find(|p| p.id == id)?;
        let content = self.pane_bar_of(pane);
        let bar = self.pane_bar_drawn(id)?.bar;
        let BarHit::Button(button) = hit else {
            // What a reboot does with it: what the toggle's toast said,
            // kept in sight.
            let reboot = (pane.herdr.as_ref()).map_or(Reboot::Nothing, |h| self.pane_reboot(h));
            return Some(label_tooltip(&content.label, bar, &reboot));
        };
        let rect = self.bar_button_rect(id, button)?;
        let mut tip = button_tooltip(button, rect, &self.ui.keys.keymap.help());
        // What it runs again, when nothing runs (see `PaneRecord::last`).
        if button == BarButton::Restart && content.status == BarStatus::Exited {
            tip.text = format!("Restart: {}", content.label);
        }
        Some(match button_unavailable(button, &content) {
            Some(why) => tip.fields(vec![("Unavailable".into(), why.into())]),
            None => tip,
        })
    }

    /// The menu a right press at `pos` on a pane's bar opens, if any.
    pub(crate) fn pane_bar_menu(&self, pos: Point<f64, Logical>) -> Option<MenuSpec> {
        let (id, _) = self.pane_bar_at(pos)?;
        let tab = self.tab()?;
        let pane = tab.panes.iter().find(|p| p.id == id)?;
        let mut content = self.pane_bar_of(pane);
        // Here rather than in `pane_bar_content`, which every bar calls
        // every frame.
        let ws = self.workspace()?;
        content.other_tabs = self
            .tab_views(ws)
            .into_iter()
            .enumerate()
            .filter(|(t, _)| *t != ws.active_tab)
            .map(|(t, view)| (t, view.title))
            .collect();
        content.pane_count = tab.layout.as_ref().map_or(0, |l| l.leaves().len());
        content.zoomed = tab.zoomed() == Some(id);
        Some(bar_menu(pos, id, &content, &self.ui.keys.keymap.help()))
    }

    /// Light up the bar button under the pointer at `pos`, if any.
    pub fn pane_bar_hover(&mut self, pos: Option<Point<f64, Logical>>) {
        self.ui.hover.pane_bar = pos
            .and_then(|pos| self.pane_bar_at(pos))
            .and_then(|(id, hit)| match hit {
                BarHit::Button(button) => Some((id, button)),
                BarHit::Label => None,
            });
    }

    /// A click on pane `id`'s bar: it takes the focus, and its buttons do
    /// what they say.
    pub fn pane_bar_click(&mut self, id: u32, hit: BarHit) {
        self.focus_pane(|_| Some(id));
        let BarHit::Button(button) = hit else {
            return;
        };
        let step = match button {
            BarButton::SendPrompt => return self.send_focused_prompt(),
            BarButton::Chat | BarButton::Screen => return self.toggle_pane_chat(id),
            BarButton::Back => WebStep::Back,
            BarButton::Forward => WebStep::Forward,
            BarButton::Reload => return self.hold_reload(id),
            BarButton::CopyUrl => return self.copy_pane_url(id),
            BarButton::Scrollback => return self.open_scrollback(id),
            BarButton::Zoom | BarButton::Unzoom => return self.zoom_pane(id),
            BarButton::Close => return self.close_pane(),
            BarButton::Restart | BarButton::Stop => {
                let Some(pane_id) = self.tab().and_then(|tab| tab.herdr_pane(id)) else {
                    return;
                };
                let pane_id = pane_id.pane_id.clone();
                if button == BarButton::Restart {
                    self.restart_pane(&pane_id);
                } else {
                    self.stop_pane(&pane_id);
                }
                return;
            }
        };
        self.web_pane_step(id, step);
    }

    /// Where `button` is on pane `id`'s bar in the active tab, as drawn.
    fn bar_button_rect(&self, id: u32, button: BarButton) -> Option<Rect> {
        (self.pane_bar_drawn(id)?.buttons.iter())
            .find(|(b, _)| *b == button)
            .map(|(_, rect)| *rect)
    }

    /// The left button went down on pane `id`'s Reload: let go before
    /// `RELOAD_HOLD`, the page reloads (see `ui::pointer::release`); held on,
    /// a menu offers reloading past the browser's cache too.
    fn hold_reload(&mut self, id: u32) {
        let since = Instant::now();
        let hold = crate::ui::pointer::Grab::ReloadHold(id, since);
        self.ui.mouse.grab = Some(hold.clone());
        let open = move |_, _: &mut (), state: &mut Gerdr| {
            // Let go already, or held again since: not this hold's menu.
            if state.ui.mouse.grab.as_ref() == Some(&hold) {
                state.ui.mouse.grab = None;
                state.open_reload_menu(id);
            }
            TimeoutAction::Drop
        };
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(RELOAD_HOLD), open)
        {
            tracing::warn!("timing the reload hold: {err}");
        }
    }

    /// The button came up soon on pane `id`'s Reload: its page reloads.
    pub(crate) fn reload_released(&mut self, id: u32) {
        self.web_pane_step(id, WebStep::Reload);
    }

    /// The menu under pane `id`'s Reload, held down.
    fn open_reload_menu(&mut self, id: u32) {
        let Some(anchor) = self.bar_button_rect(id, BarButton::Reload) else {
            return;
        };
        let Some(pane) = self
            .tab()
            .and_then(|tab| tab.panes.iter().find(|p| p.id == id))
        else {
            return;
        };
        let enabled = self.pane_bar_of(pane).can_restart;
        let items = reload_rows(id, enabled, &self.ui.keys.keymap.help()).into();
        self.open_menu(MenuSpec { anchor, items });
    }

    /// Copy the address of the web page pane `id` of the active tab shows.
    pub fn copy_pane_url(&mut self, id: u32) {
        let url = self
            .tab()
            .and_then(|tab| tab.panes.iter().find(|p| p.id == id))
            .and_then(web_page)
            .map(str::to_owned);
        match url {
            Some(url) => {
                self.copy_text(url);
                self.toast("Copied the link".into(), Level::Info);
            }
            None => self.show_notice("Not a web page".into()),
        }
    }

    /// The herdr pane of the active tab's focused pane, if it is a terminal.
    fn focused_terminal(&self) -> Option<String> {
        let tab = self.tab()?;
        tab.herdr_pane(tab.focused_id()?).map(|p| p.pane_id.clone())
    }

    /// Send the prompt of the stage agent waiting in the focused terminal.
    pub fn send_focused_prompt(&mut self) {
        let waiting = self.focused_terminal().and_then(|p| self.waiting_stage(&p));
        match (waiting, self.project.clone()) {
            (Some((slug, stage)), Some(project)) => {
                self.flow_do(&project, &slug, crate::flow::Act::Send { stage });
            }
            _ => self.show_notice("No agent in this pane waits for a prompt".into()),
        }
    }

    /// Run the focused terminal's command again, or load the focused web
    /// page again.
    pub fn restart_focused_pane(&mut self) {
        if let Some(pane_id) = self.focused_terminal() {
            return self.restart_pane(&pane_id);
        }
        let page = self.tab().and_then(|tab| {
            let id = tab.focused_id()?;
            tab.panes
                .iter()
                .find(|p| p.id == id)
                .filter(|p| web_page(p).is_some())?;
            Some(id)
        });
        match page {
            Some(id) if self.web_pane_step(id, WebStep::Reload) => {}
            Some(_) => self.show_notice("gerdr can't reload this page".into()),
            None => self.show_notice("Not a terminal pane".into()),
        }
    }

    pub fn stop_focused_pane(&mut self) {
        match self.focused_terminal() {
            Some(pane_id) => self.stop_pane(&pane_id),
            None => self.show_notice("Not a terminal pane".into()),
        }
    }

    /// Stop what runs in herdr pane `pane_id` and run its last command
    /// again; while it is being stopped, have it run again after all.
    pub fn restart_pane(&mut self, pane_id: &str) {
        // A run command's pane: the flow daemon restarts it (ADR 0029).
        if self.run_console_key(pane_id, true) {
            return;
        }
        let content = self.pane_bar_content(pane_id);
        if let Some(job) = self.session.pane_jobs.get(pane_id) {
            if content.can_restart {
                job.rerun.store(true, Ordering::Relaxed);
            }
            return;
        }
        if !content.can_restart {
            return self.show_notice("Nothing to restart in this pane".into());
        }
        let captured = self
            .session
            .last_commands
            .get(pane_id)
            .map(|r| r.captured.clone());
        self.start_job(pane_id, content.label, captured.as_ref(), true);
    }

    /// The commands of workspace `w` to restart, each with its herdr
    /// pane, in the folder and environment it ran with: those that run
    /// again after a reboot (see `PaneRecord::restart_command`), and the
    /// services that exited since (see `Remembered::long`) unless the
    /// user said not to run them again. A pane where something else runs
    /// in front of its command (an editor, a pager) is left alone, and so
    /// is an agent: it has nothing to reload, and restarting would interrupt
    /// its work. A reboot still brings it back, and its pane bar restarts it.
    pub fn workspace_restarts(&self, w: usize) -> Vec<(String, Captured)> {
        self.restarts_of(w).collect()
    }

    /// Whether workspace `w` has a command to restart (`workspace_restarts`):
    /// asked every frame, so none is copied out for it.
    pub fn has_restarts(&self, w: usize) -> bool {
        self.restarts_of(w).next().is_some()
    }

    /// What a reboot does with herdr pane `pane` (see `reboot::after_reboot`),
    /// its workspace's shared commands as the shared file was last read.
    pub(crate) fn pane_reboot(&self, pane: &PaneInfo) -> Reboot<'_> {
        let Some(ws) = self.herdr_record(&pane.workspace_id) else {
            return Reboot::Nothing;
        };
        let Some(record) = ws.panes.iter().find(|r| r.pane_id == pane.pane_id) else {
            return Reboot::Nothing;
        };
        after_reboot(record, self.life.shared.shared_commands(&ws.id))
    }

    /// `workspace_restarts`, one at a time.
    fn restarts_of(&self, w: usize) -> impl Iterator<Item = (String, Captured)> + '_ {
        let ws = self.workspaces.get(w);
        let tabs = ws.map_or(&[][..], |ws| &ws.tabs[..]);
        let record = ws.and_then(|ws| self.record(&ws.record));
        // A workspace in the shared file restarts only its shared commands.
        let shared = record.is_some_and(|r| self.life.shared.shared_commands(&r.id).is_some());
        let ws_dir = record.map(|r| r.dir.clone());
        tabs.iter()
            .flat_map(Tab::herdr_panes)
            .filter_map(move |pane| {
                // A command's pane: the daemon restarts it (ADR 0029).
                if let Some(command) = self.run_command_of(&pane.pane_id) {
                    let captured = Captured {
                        command,
                        cwd: None,
                        env: Vec::new(),
                    };
                    return Some((pane.pane_id.clone(), captured));
                }
                let content = self.pane_bar_content(&pane.pane_id);
                if matches!(content.status, BarStatus::Running | BarStatus::Agent(_))
                    && !content.can_restart
                {
                    return None;
                }
                let record = self.pane_record(pane);
                let remembered = self.session.last_commands.get(&pane.pane_id);
                if let Reboot::Runs { command, shared } = self.pane_reboot(pane) {
                    let captured = match (remembered, record) {
                        (Some(r), _) if r.captured.command == command => r.captured.clone(),
                        // The file's line, typed in the workspace's folder.
                        _ if shared => Captured {
                            command: command.to_owned(),
                            cwd: ws_dir.clone().or_else(|| pane.cwd.clone()),
                            env: Vec::new(),
                        },
                        (_, record) => Captured {
                            command: command.to_owned(),
                            cwd: (record.and_then(|r| r.cwd.clone())).or_else(|| pane.cwd.clone()),
                            env: record.map(|r| r.env.clone()).unwrap_or_default(),
                        },
                    };
                    return Some((pane.pane_id.clone(), captured));
                }
                if shared {
                    return None;
                }
                let service = remembered.filter(|r| r.long)?;
                let skipped = record.is_some_and(|r| r.skip.contains(&service.captured.command));
                (content.status == BarStatus::Exited && !skipped)
                    .then(|| (pane.pane_id.clone(), service.captured.clone()))
            })
            .filter(|(pane_id, captured)| {
                let seen = self
                    .session
                    .pane_state(pane_id)
                    .is_some_and(|p| p.agent.is_some());
                !holds_agent(seen, &captured.command, &self.settings.agent_config)
            })
    }

    /// Stop each of `restarts` (commands, by herdr pane) and run it again,
    /// as a reboot would: after a pull or a checkout, for what doesn't
    /// reload by itself (see `restart`).
    pub fn restart_commands(&mut self, restarts: Vec<(String, Captured)>) {
        let mut count = restarts.len();
        let now = Instant::now();
        // Run commands' panes: the flow daemon restarts them, all in one ask.
        let mut runs: Vec<(String, String)> = Vec::new();
        for (pane_id, captured) in restarts {
            if let Some((project, id, _)) = self.run_of_pane(&pane_id) {
                runs.push((project, id));
                continue;
            }
            // A service from now on, crashing again or not.
            match self.session.last_commands.get_mut(&pane_id) {
                Some(r) if r.captured.command == captured.command => r.long = true,
                _ => {
                    let service = Remembered::service(captured.clone(), now);
                    self.session.last_commands.insert(pane_id.clone(), service);
                }
            }
            if let Some(job) = self.session.pane_jobs.get(&pane_id) {
                if job.can_rerun {
                    job.rerun.store(true, Ordering::Relaxed);
                }
                continue;
            }
            let label =
                chrome::command_line(&captured.command).unwrap_or_else(|| captured.command.clone());
            self.start_job(&pane_id, label, Some(&captured), true);
        }
        if let Some((project, _)) = runs.first() {
            let project = project.clone();
            let held = runs.len();
            let only = runs.into_iter().map(|(_, id)| id).collect();
            // Not trusted yet, they wait for its question.
            if !self.run_restart_as(&project, only, None) {
                count -= held;
            }
        }
        match count {
            0 => {}
            1 => self.show_notice("Restarting 1 command".to_owned()),
            n => self.show_notice(format!("Restarting {n} commands")),
        }
    }

    /// Stop what runs in herdr pane `pane_id`; while it is being restarted,
    /// leave it stopped.
    pub fn stop_pane(&mut self, pane_id: &str) {
        if self.run_console_key(pane_id, false) {
            return;
        }
        let content = self.pane_bar_content(pane_id);
        if let Some(job) = self.session.pane_jobs.get(pane_id) {
            if content.can_stop {
                job.rerun.store(false, Ordering::Relaxed);
            }
            return;
        }
        if !content.can_stop {
            return self.show_notice("Nothing runs in this pane".into());
        }
        let captured = self
            .session
            .last_commands
            .get(pane_id)
            .map(|r| r.captured.clone());
        self.start_job(pane_id, content.label, captured.as_ref(), false);
    }

    /// Stop what runs in herdr pane `pane_id`, called `command`, and run
    /// `captured` (its last command) again if `rerun`.
    fn start_job(
        &mut self,
        pane_id: &str,
        command: String,
        captured: Option<&Captured>,
        rerun: bool,
    ) {
        let Some(socket) = self
            .session
            .herdr
            .as_ref()
            .map(|h| h.socket().to_path_buf())
        else {
            return;
        };
        let Some(tx) = self.job_sender() else {
            return;
        };
        // No tools: asking poetry or pipenv mustn't hold up the main thread.
        let line = captured
            .map(|c| Plan::new(&restart_prep(pane_id, c), &Tools::default()))
            .filter(|plan| !plan.is_empty());
        let flag = Arc::new(AtomicBool::new(rerun));
        let job = Job {
            rerun: flag.clone(),
            can_rerun: line.is_some(),
            command,
            phase: None,
            restarted: None,
        };
        match spawn_job(socket, pane_id.to_owned(), line, flag, tx) {
            Ok(()) => {
                self.session.pane_jobs.insert(pane_id.to_owned(), job);
            }
            Err(err) => tracing::warn!("stopping pane {pane_id}: {err}"),
        }
    }

    /// Where the jobs report, set up on first use.
    fn job_sender(&mut self) -> Option<channel::Sender<JobEvent>> {
        if self.pane_job_tx.is_none() {
            let (tx, rx) = channel::channel::<JobEvent>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg(event) = event {
                    state.on_job_event(event);
                }
            });
            match inserted {
                Ok(_) => self.pane_job_tx = Some(tx),
                Err(err) => tracing::warn!("pane jobs: {err}"),
            }
        }
        self.pane_job_tx.clone()
    }

    /// A job's report. One of a project switched away from is about panes
    /// no longer known, and goes unheard.
    fn on_job_event(&mut self, event: JobEvent) {
        match event {
            JobEvent::Phase(pane_id, phase) => {
                if let Some(job) = self.session.pane_jobs.get_mut(&pane_id) {
                    job.phase = Some(phase);
                }
            }
            JobEvent::Finished(pane_id, outcome) => {
                let Some(job) = self.session.pane_jobs.get_mut(&pane_id) else {
                    return;
                };
                if outcome == Outcome::Restarted {
                    let at = Instant::now();
                    job.restarted = Some(at);
                    self.settle_job(pane_id, at);
                    return;
                }
                let command = self
                    .session
                    .pane_jobs
                    .remove(&pane_id)
                    .map(|job| job.command)
                    .unwrap_or_default();
                match outcome {
                    Outcome::GaveUp => self.show_error(format!("Couldn't stop {command}")),
                    Outcome::Failed => self.show_error(format!("Couldn't restart {command}")),
                    _ => {}
                }
            }
        }
    }

    /// Forget the job of pane `pane_id`, which restarted its command `at`,
    /// in a moment.
    fn settle_job(&mut self, pane_id: String, at: Instant) {
        let forget = move |_, _: &mut (), state: &mut Gerdr| {
            if state
                .session
                .pane_jobs
                .get(&pane_id)
                .is_some_and(|job| job.restarted == Some(at))
            {
                state.session.pane_jobs.remove(&pane_id);
            }
            TimeoutAction::Drop
        };
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(SETTLE), forget)
        {
            tracing::warn!("pane jobs: {err}");
        }
    }
}

impl crate::state::Session {
    /// What herdr last said of pane `pane_id`.
    pub(crate) fn pane_state(&self, pane_id: &str) -> Option<&PaneState> {
        self.tabs
            .values()
            .flat_map(|detail| &detail.panes)
            .find(|p| p.pane_id == pane_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHELL: i32 = 100;

    fn process(pid: i32, name: &str, cmdline: &str) -> Process {
        Process {
            pid,
            name: name.into(),
            argv: cmdline.split_whitespace().map(str::to_owned).collect(),
            cmdline: cmdline.into(),
            cwd: None,
        }
    }

    /// A pane whose shell is at its prompt.
    fn at_prompt() -> ProcessInfo {
        ProcessInfo {
            shell_pid: Some(SHELL),
            foreground_process_group_id: Some(SHELL),
            foreground_processes: vec![process(SHELL, "zsh", "/usr/bin/zsh")],
        }
    }

    /// A pane running `cmdline` as process `pid`, leading its group.
    fn running(pid: i32, cmdline: &str) -> ProcessInfo {
        let name = cmdline.split_whitespace().next().unwrap_or_default();
        ProcessInfo {
            shell_pid: Some(SHELL),
            foreground_process_group_id: Some(pid),
            foreground_processes: vec![process(pid, name, cmdline)],
        }
    }

    /// The line a POSIX shell gets to run `c` again.
    fn restart_line(c: &Captured) -> String {
        let prep = restart_prep("p1", c);
        Plan::new(&prep, &Tools::default())
            .line(Shell::Posix)
            .unwrap()
    }

    fn captured(command: &str, cwd: Option<&str>, env: &[(&str, &str)]) -> Captured {
        Captured {
            command: command.into(),
            cwd: cwd.map(PathBuf::from),
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn busy(pid: i32, command: &str) -> Foreground {
        Foreground::Busy {
            pid,
            captured: captured(command, None, &[]),
        }
    }

    fn job(command: &str, rerun: bool) -> Job {
        Job {
            rerun: Arc::new(AtomicBool::new(rerun)),
            can_rerun: true,
            command: command.into(),
            phase: None,
            restarted: None,
        }
    }

    #[test]
    fn interrupt_comes_first_then_term_after_three_seconds_then_kill() {
        let run = Seen::Running(42);
        let secs = Duration::from_secs;
        assert_eq!(next(run, None, false), Next::Signal(Phase::Interrupt, 42));
        assert_eq!(
            next(run, Some((Phase::Interrupt, secs(2))), false),
            Next::Wait
        );
        assert_eq!(
            next(run, Some((Phase::Interrupt, secs(3))), true),
            Next::Signal(Phase::Terminate, 42)
        );
        assert_eq!(
            next(run, Some((Phase::Terminate, secs(1))), false),
            Next::Wait
        );
        assert_eq!(
            next(run, Some((Phase::Terminate, secs(2))), false),
            Next::Signal(Phase::Kill, 42)
        );
    }

    #[test]
    fn gives_up_a_second_after_kill() {
        let run = Seen::Running(42);
        let ms = Duration::from_millis;
        assert_eq!(next(run, Some((Phase::Kill, ms(900))), false), Next::Wait);
        assert_eq!(
            next(run, Some((Phase::Kill, ms(1000))), false),
            Next::GaveUp
        );
    }

    #[test]
    fn a_prompt_reruns_only_when_restarting() {
        assert_eq!(next(Seen::Prompt, None, true), Next::Rerun);
        assert_eq!(next(Seen::Prompt, None, false), Next::Done);
        let sent = Some((Phase::Interrupt, Duration::ZERO));
        assert_eq!(next(Seen::Prompt, sent, true), Next::Rerun);
        assert_eq!(next(Seen::Starting, sent, true), Next::Wait);
    }

    #[test]
    fn a_gone_pane_ends_the_job() {
        assert_eq!(next(Seen::Gone, None, true), Next::Done);
        assert_eq!(seen(&Err("no pane".into())), Seen::Gone);
    }

    #[test]
    fn seen_reads_prompt_busy_and_starting() {
        assert_eq!(seen(&Ok(at_prompt())), Seen::Prompt);
        assert_eq!(seen(&Ok(running(7, "npm run dev"))), Seen::Running(7));
        assert_eq!(seen(&Ok(ProcessInfo::default())), Seen::Starting);
        // A shell run from the first one is its prompt too.
        assert_eq!(seen(&Ok(running(7, "bash"))), Seen::Prompt);
    }

    #[test]
    fn a_new_leader_is_remembered_with_its_folder() {
        let mut memory = HashMap::new();
        let cwd = Path::new("/w/app");
        remember(
            &mut memory,
            "p1",
            Some(&busy(7, "npm run dev")),
            Some(cwd),
            Instant::now(),
        );
        let r = &memory["p1"];
        assert_eq!((r.pid, r.captured.command.as_str()), (7, "npm run dev"));
        assert_eq!(r.captured.cwd.as_deref(), Some(cwd));
        // Its own folder, when it ran elsewhere, wins.
        let elsewhere = Foreground::Busy {
            pid: 8,
            captured: captured("make", Some("/w/lib"), &[]),
        };
        remember(
            &mut memory,
            "p1",
            Some(&elsewhere),
            Some(cwd),
            Instant::now(),
        );
        assert_eq!(
            memory["p1"].captured.cwd.as_deref(),
            Some(Path::new("/w/lib"))
        );
    }

    #[test]
    fn a_command_running_long_is_a_service_and_its_reruns_too() {
        let mut memory = HashMap::new();
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        remember(
            &mut memory,
            "p1",
            Some(&busy(7, "celery worker")),
            None,
            start,
        );
        remember(
            &mut memory,
            "p1",
            Some(&busy(7, "celery worker")),
            None,
            at(59),
        );
        assert!(!memory["p1"].long);
        remember(
            &mut memory,
            "p1",
            Some(&busy(7, "celery worker")),
            None,
            at(60),
        );
        assert!(memory["p1"].long);
        // It crashed; run again, it is one at once, however soon it ends.
        remember(&mut memory, "p1", Some(&Foreground::Idle), None, at(70));
        remember(
            &mut memory,
            "p1",
            Some(&busy(8, "celery worker")),
            None,
            at(80),
        );
        assert!(memory["p1"].long);
        // Another command isn't, until it has run long itself.
        remember(&mut memory, "p1", Some(&busy(9, "git pull")), None, at(90));
        assert!(!memory["p1"].long);
        remember(
            &mut memory,
            "p1",
            Some(&busy(10, "celery worker")),
            None,
            at(95),
        );
        assert!(!memory["p1"].long);
    }

    #[test]
    fn a_service_run_again_by_gerdr_stays_one() {
        let mut memory = HashMap::new();
        let now = Instant::now();
        let service = Remembered::service(captured("npm run dev", None, &[]), now);
        assert_eq!((service.pid, service.long), (0, true));
        memory.insert("p1".to_owned(), service);
        remember(&mut memory, "p1", Some(&busy(7, "npm run dev")), None, now);
        assert_eq!((memory["p1"].pid, memory["p1"].long), (7, true));
    }

    #[test]
    fn the_same_leader_keeps_its_first_command() {
        let mut memory = HashMap::new();
        remember(
            &mut memory,
            "p1",
            Some(&busy(7, "uvicorn app:app")),
            None,
            Instant::now(),
        );
        remember(
            &mut memory,
            "p1",
            Some(&busy(7, "uvicorn worker")),
            None,
            Instant::now(),
        );
        assert_eq!(memory["p1"].captured.command, "uvicorn app:app");
    }

    #[test]
    fn idle_and_denied_keep_the_last_command() {
        let mut memory = HashMap::new();
        remember(
            &mut memory,
            "p1",
            Some(&busy(7, "npm run dev")),
            None,
            Instant::now(),
        );
        remember(
            &mut memory,
            "p1",
            Some(&Foreground::Idle),
            None,
            Instant::now(),
        );
        let denied = Foreground::Untracked {
            pid: 9,
            denied: true,
        };
        remember(&mut memory, "p1", Some(&denied), None, Instant::now());
        remember(&mut memory, "p1", None, None, Instant::now());
        assert_eq!(memory["p1"].captured.command, "npm run dev");
        assert_eq!(memory.len(), 1);
    }

    #[test]
    fn restart_line_cds_and_restores_the_venv_it_had() {
        let dir = std::env::temp_dir().join(format!("gerdr-restart-{}", std::process::id()));
        let venv = dir.join(".venv");
        std::fs::create_dir_all(venv.join("bin")).unwrap();
        std::fs::write(venv.join("bin/activate"), "").unwrap();
        let venv_s = venv.to_string_lossy().into_owned();
        let dir_s = dir.to_string_lossy().into_owned();
        let c = captured(
            "python manage.py runserver",
            Some(&dir_s),
            &[("VIRTUAL_ENV", &venv_s), ("MISE_NODE_VERSION", "20")],
        );
        let line = restart_line(&c);
        assert_eq!(
            line,
            format!(
                " . {venv_s}/bin/activate && export MISE_NODE_VERSION=20 \
                 && cd {dir_s} && python manage.py runserver"
            )
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restart_without_a_venv_activates_none() {
        // A venv right there isn't one the command ran in.
        let dir = std::env::temp_dir().join(format!("gerdr-novenv-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".venv/bin")).unwrap();
        std::fs::write(dir.join(".venv/bin/activate"), "").unwrap();
        let dir_s = dir.to_string_lossy().into_owned();
        let c = captured("npm run dev", Some(&dir_s), &[]);
        let line = restart_line(&c);
        assert_eq!(line, format!(" cd {dir_s} && npm run dev"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bar_content_of_the_remembered_command_running() {
        let remembered = Remembered {
            pid: 7,
            captured: captured("npm run dev", None, &[]),
            since: Instant::now(),
            long: false,
        };
        let content = bar_content(
            Some(&running(7, "/usr/bin/npm run dev")),
            Some(&remembered),
            None,
        );
        assert_eq!(content.label, "npm run dev");
        assert_eq!(content.status, BarStatus::Running);
        assert!(content.can_restart && content.can_stop);
    }

    #[test]
    fn a_workspace_restart_leaves_agents_out() {
        let config = BTreeMap::new();
        // By its command, also once it has exited and herdr sees nothing.
        assert!(holds_agent(false, "claude --resume 062f528e", &config));
        // An agent herdr sees, whatever its command line says.
        assert!(holds_agent(true, "./run-bot.sh", &config));
        assert!(!holds_agent(false, "npm run dev", &config));
    }

    #[test]
    fn an_agent_runs_only_at_work_as_its_bar_says() {
        use AgentStatus::{Blocked, Done, Idle, Unknown, Working};
        let running = BarStatus::Running;
        assert_eq!(status_with_agent(running, None), running);
        assert_eq!(status_with_agent(running, Some(Working)), running);
        for agent in [Idle, Blocked, Done, Unknown] {
            let status = status_with_agent(running, Some(agent));
            assert_eq!(status, BarStatus::Agent(agent));
            // Still something to ask about before closing, in sight.
            assert!(status.runs());
        }
        // Gone or being stopped, the agent's word doesn't count.
        for other in [BarStatus::Idle, BarStatus::Exited, BarStatus::Working] {
            assert_eq!(status_with_agent(other, Some(Idle)), other);
        }
    }

    #[test]
    fn bar_content_of_something_else_running() {
        let remembered = Remembered {
            pid: 7,
            captured: captured("npm run dev", None, &[]),
            since: Instant::now(),
            long: false,
        };
        let content = bar_content(Some(&running(9, "vim notes")), Some(&remembered), None);
        assert_eq!(content.label, "vim notes");
        assert!(!content.can_restart && content.can_stop);
    }

    #[test]
    fn bar_content_of_a_script_running() {
        let content = bar_content(Some(&running(9, "/bin/bash ./runlocal.sh")), None, None);
        assert_eq!(content.status, BarStatus::Running);
        assert!(content.can_stop);
    }

    #[test]
    fn bar_content_of_an_exited_command() {
        let remembered = Remembered {
            pid: 7,
            captured: captured("npm run dev", None, &[]),
            since: Instant::now(),
            long: false,
        };
        let content = bar_content(Some(&at_prompt()), Some(&remembered), None);
        assert_eq!(
            (content.label.as_str(), content.note, content.status),
            ("npm run dev", Some("exited"), BarStatus::Exited)
        );
        assert!(content.can_restart && !content.can_stop);
    }

    #[test]
    fn bar_content_of_a_bare_shell() {
        let content = bar_content(Some(&at_prompt()), None, None);
        assert_eq!(
            (content.label.as_str(), content.status),
            ("zsh", BarStatus::Idle)
        );
        assert!(!content.can_restart && !content.can_stop);
        let unknown = bar_content(None, None, None);
        assert_eq!(unknown.label, "shell");
    }

    #[test]
    fn bar_content_of_a_job_offers_the_other_button() {
        let mut restarting = job("npm run dev", true);
        let content = bar_content(Some(&running(7, "npm run dev")), None, Some(&restarting));
        assert_eq!(
            (content.note, content.status),
            (Some("restarting…"), BarStatus::Working)
        );
        assert!(!content.can_restart && content.can_stop);

        restarting.phase = Some(Phase::Terminate);
        let content = bar_content(None, None, Some(&restarting));
        assert_eq!(content.note, Some("terminating…"));

        let stopping = job("npm run dev", false);
        let content = bar_content(None, None, Some(&stopping));
        assert_eq!(content.note, Some("stopping…"));
        assert!(content.can_restart && !content.can_stop);

        restarting.restarted = Some(Instant::now());
        let content = bar_content(None, None, Some(&restarting));
        assert_eq!(content.note, Some("restarting…"));
        assert!(!content.can_restart && !content.can_stop);
    }

    #[test]
    fn unavailable_buttons_say_why() {
        let idle = bar_content(Some(&at_prompt()), None, None);
        assert_eq!(
            button_unavailable(BarButton::Restart, &idle),
            Some("nothing has run here to run again")
        );
        assert_eq!(
            button_unavailable(BarButton::Stop, &idle),
            Some("nothing runs here")
        );
        assert_eq!(button_unavailable(BarButton::Scrollback, &idle), None);
        let web = BarContent {
            buttons: BarButtons::Web { history: true },
            ..idle.clone()
        };
        let why = button_unavailable(BarButton::Back, &web).unwrap();
        assert!(why.contains("extension"), "{why}");
        assert!(button_unavailable(BarButton::Reload, &web).is_some());
        let followed = BarContent {
            can_restart: true,
            can_forward: true,
            ..web
        };
        assert_eq!(
            button_unavailable(BarButton::Back, &followed),
            Some("nothing to go back to")
        );
        assert_eq!(button_unavailable(BarButton::Forward, &followed), None);
        assert_eq!(button_unavailable(BarButton::Reload, &followed), None);
        let tip = label_tooltip("npm run dev", Rect::default(), &Reboot::Nothing);
        assert_eq!(tip.text, "npm run dev");
        assert!(tip.fields.iter().any(|(k, _)| k == "Double-click"));
        assert!(!tip.fields.iter().any(|(k, _)| k == "After a reboot"));
        let skipped = label_tooltip("npm run dev", Rect::default(), &Reboot::Skipped("x"));
        assert_eq!(
            skipped.fields[0],
            ("After a reboot".into(), "Won't run again".into())
        );
        let runs = Reboot::Runs {
            command: "x",
            shared: true,
        };
        let kept = label_tooltip("npm run dev", Rect::default(), &runs);
        assert_eq!(kept.fields[0].1, "Runs again");
        let extra = label_tooltip("npm run dev", Rect::default(), &Reboot::Extra("x"));
        assert!(extra.fields[0].1.starts_with("Doesn't start"));
    }

    #[test]
    fn key_hints_come_from_the_help() {
        let help = crate::keys::Keymap::default().help();
        assert_eq!(
            hint_for(&help, Action::RestartPane).as_deref(),
            Some("Ctrl+B A")
        );
        assert_eq!(
            hint_for(&help, Action::StopPane).as_deref(),
            Some("Ctrl+B S")
        );
        assert_eq!(
            hint_for(&help, Action::Split(Dir::Right)).as_deref(),
            Some("Ctrl+B V")
        );
        assert_eq!(
            hint_for(&help, Action::Split(Dir::Down)).as_deref(),
            Some("Ctrl+B -")
        );
        assert_eq!(
            hint_for(&help, Action::ClosePane).as_deref(),
            Some("Ctrl+B X")
        );
        // An action on a line of its own, with several keys: the first.
        let restart = Some(crate::chrome::HelpPress::Action(Action::RestartPane));
        let own = Help {
            prefix: "Ctrl+A".into(),
            rows: vec![("r / Shift+R".into(), "Restart the pane's command".into())],
            presses: vec![vec![restart; 2]],
        };
        assert_eq!(
            hint_for(&own, Action::RestartPane).as_deref(),
            Some("Ctrl+A r")
        );
        assert_eq!(hint_for(&own, Action::StopPane), None);
    }

    #[test]
    fn bar_buttons_have_tooltips_with_their_keys() {
        let help = crate::keys::Keymap::default().help();
        let rect = Rect::new((500, 50).into(), (24, 24).into());
        let tip = button_tooltip(BarButton::Restart, rect, &help);
        assert_eq!(
            (tip.text.as_str(), tip.key.as_deref(), tip.anchor),
            ("Restart", Some("Ctrl+B A"), rect)
        );
        let tip = button_tooltip(BarButton::Stop, rect, &help);
        assert_eq!(
            (tip.text.as_str(), tip.key.as_deref()),
            ("Stop", Some("Ctrl+B S"))
        );
        let tip = button_tooltip(BarButton::Chat, rect, &help);
        assert_eq!(
            (tip.text.as_str(), tip.key.as_deref()),
            ("Show as chat", Some("Ctrl+B E"))
        );
    }

    #[test]
    fn an_agent_pane_s_menu_flips_its_chat() {
        let help = crate::keys::Keymap::default().help();
        let shown = |chat| {
            let content = BarContent {
                buttons: BarButtons::Agent {
                    chat,
                    waiting: true,
                },
                ..bar_content(Some(&running(9, "claude")), None, None)
            };
            let menu = bar_menu((0.0, 0.0).into(), 4, &content, &help);
            let at = (menu.items.iter())
                .position(|i| i.action == MenuAction::ToggleChat(4))
                .unwrap();
            let item = &menu.items[at];
            // After its prompt to send, before what the terminal does.
            assert_eq!(menu.items[at - 1].action, MenuAction::SendPrompt(4));
            assert_eq!(item.hint.as_deref(), Some("Ctrl+B E"));
            item.label.clone()
        };
        assert_eq!(shown(false), "Show as chat");
        assert_eq!(shown(true), "Show screen");
    }

    #[test]
    fn the_bar_menu_offers_what_the_pane_can_do() {
        let help = crate::keys::Keymap::default().help();
        let content = BarContent {
            other_tabs: vec![(0, "zsh".into()), (2, "vim notes".into())],
            pane_count: 2,
            ..bar_content(Some(&at_prompt()), None, None)
        };
        let menu = bar_menu((300.5, 60.2).into(), 7, &content, &help);
        assert_eq!(menu.anchor, Rect::new((301, 60).into(), (0, 0).into()));
        let labels: Vec<&str> = menu.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Split right",
                "Split down",
                "Flip split",
                "Zoom pane",
                "Move to new tab",
                "Move to tab: zsh",
                "Move to tab: vim notes",
                "Select and copy",
                "Restart",
                "Stop",
                "Close pane"
            ]
        );
        let actions: Vec<&MenuAction> = menu.items.iter().map(|i| &i.action).collect();
        assert_eq!(
            actions,
            [
                &MenuAction::SplitPane(7, Dir::Right),
                &MenuAction::SplitPane(7, Dir::Down),
                &MenuAction::FlipPane(7),
                &MenuAction::ZoomPane(7),
                &MenuAction::PaneToTab(7, None),
                &MenuAction::PaneToTab(7, Some(0)),
                &MenuAction::PaneToTab(7, Some(2)),
                &MenuAction::Scrollback(7),
                &MenuAction::RestartPane(7),
                &MenuAction::StopPane(7),
                &MenuAction::ClosePane(7),
            ]
        );
        let enabled: Vec<bool> = menu.items.iter().map(|i| i.enabled).collect();
        assert_eq!(
            enabled,
            [
                true, true, true, true, true, true, true, true, false, false, true
            ]
        );
        let hints: Vec<Option<&str>> = menu.items.iter().map(|i| i.hint.as_deref()).collect();
        assert_eq!(
            hints[2..5],
            [Some("Ctrl+B Space"), Some("Ctrl+B Z"), Some("Ctrl+B !")]
        );
        assert_eq!(hints[5..7], [None, None]);
        assert_eq!(hints[7..9], [Some("Ctrl+B ["), Some("Ctrl+B A")]);
        // With a command running: stop; with one exited: restart. A pane
        // alone in its tab has no split to flip, nothing to zoom over, and
        // no other tab to go to.
        let running = bar_content(Some(&running(9, "npm run dev")), None, None);
        let menu = bar_menu((0.0, 0.0).into(), 1, &running, &help);
        assert!(!menu.items[2].enabled && !menu.items[3].enabled);
        assert_eq!(menu.items[6].label, "Restart");
        assert!(!menu.items[6].enabled && menu.items[7].enabled);
        // A zoomed pane's menu unzooms it.
        let zoomed = BarContent {
            zoomed: true,
            ..content
        };
        let menu = bar_menu((0.0, 0.0).into(), 7, &zoomed, &help);
        assert_eq!(menu.items[3].label, "Unzoom pane");
        assert_eq!(menu.items[3].action, MenuAction::ZoomPane(7));
    }

    #[test]
    fn a_web_pages_bar_menu_goes_back_forward_and_copies() {
        let help = crate::keys::Keymap::default().help();
        let content = BarContent {
            can_restart: true,
            can_back: true,
            can_forward: false,
            buttons: BarButtons::Web { history: true },
            ..bar_content(None, None, None)
        };
        let menu = bar_menu((0.0, 0.0).into(), 3, &content, &help);
        let tail: Vec<(&str, &MenuAction, bool)> = menu.items[5..]
            .iter()
            .map(|i| (i.label.as_str(), &i.action, i.enabled))
            .collect();
        assert_eq!(
            tail,
            [
                ("Back", &MenuAction::WebStep(3, WebStep::Back), true),
                ("Forward", &MenuAction::WebStep(3, WebStep::Forward), false),
                ("Reload", &MenuAction::WebStep(3, WebStep::Reload), true),
                (
                    "Reload without cache",
                    &MenuAction::WebStep(3, WebStep::HardReload),
                    true,
                ),
                ("Copy URL", &MenuAction::CopyPaneUrl(3), true),
                ("Close pane", &MenuAction::ClosePane(3), true),
            ]
        );
        // Reload is what the restart key does on a web page.
        assert_eq!(menu.items[7].hint.as_deref(), Some("Ctrl+B A"));
        assert_eq!(menu.items[8].hint.as_deref(), Some("Ctrl+Shift+R"));
    }
}
