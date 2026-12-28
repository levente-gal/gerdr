//! A project's run commands (`workflow.run`), run from its repositories'
//! main worktrees by the flow daemon, for a browser (ADR 0025). Each runs in
//! its pane, a pane of its repository's workspace that the command sticks
//! to (ADR 0029), through a small script that keeps its process id and its
//! exit code: what runs is read from those, with no herdr to ask.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    PaneRecord, Project, RunState, WorkspaceRecord, hooks,
    hooks::Hook,
    keeper::{Kept, Save},
    lock::{self, ProjectLock},
    write_atomic,
};
use crate::{
    chrome::Theme,
    flow::{self, Daemon, Display, Level, Reply, Request},
    panes::{
        desktop::shell_quote,
        herdr::{self, Herdr},
        prepare::{self, Prep, Step},
    },
    sys::{
        clock, dirs,
        process::{self, Pid},
    },
};

#[cfg(feature = "desktop")]
pub(crate) mod desktop;

/// The herdr workspace that held the consoles before ADR 0029, by its
/// label: a window shows it and keeps no record of it, and the daemon
/// closes it once nothing of it runs.
pub const WORKSPACE: &str = "Run";
/// How long a command's pane may take to come back, its workspace brought
/// back by a herdr that just started.
const COMES_BACK: Duration = Duration::from_secs(10);
/// How long a command may take to start: its shell comes up first.
const STARTS: u64 = 15;
/// How long a command asked to stop for a restart may take.
const STOP_WAIT: Duration = Duration::from_secs(10);
/// How long they may take as the whole project stops.
const PROJECT_STOP_WAIT: Duration = Duration::from_secs(5);
/// How often a command asked to stop is looked at.
const POLL: Duration = Duration::from_millis(200);
/// The exit code of one Ctrl+C ended.
const INTERRUPTED: i32 = 130;
/// How many lines of a console's output a client is given.
const CONSOLE_LINES: usize = 1000;

/// What a client asks. `only` is one command's id; none, all of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// With the start commands first when none runs yet (`hook`): a
    /// window runs those itself, so it asks without.
    Start {
        only: Option<String>,
        #[serde(default = "yes")]
        hook: bool,
    },
    Stop {
        only: Option<String>,
    },
    Restart {
        only: String,
    },
    /// Restart each of `only`, as a workspace card's restart does.
    Restarts {
        only: Vec<String>,
    },
    /// Stop the project's whole session, its agents too, then run its stop
    /// commands (ADR 0043). Answered at once; how it ended is told every
    /// client (`Reply::ProjectStopped`). One under way is joined.
    StopProject,
    /// A window closes herdr pane `pane`: what ran in it stopped on
    /// purpose, so its end is not told, and its command has no pane now.
    Closing {
        pane: String,
    },
    /// herdr pane `from` is `to` now, moved to another workspace.
    Moved {
        from: String,
        to: String,
    },
}

fn yes() -> bool {
    true
}

/// How stopping a project ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopEnd {
    /// Its session is stopped.
    pub stopped: bool,
    /// What went wrong, as the user is told: why the session runs on, or
    /// why its stop commands didn't run or failed.
    #[serde(default)]
    pub why: Option<String>,
}

/// How a project's run commands stand, as the flow daemon tells it
/// (`Ask::Standing`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RunStanding {
    pub commands: Vec<CommandState>,
    /// What the project's commands are being made to do now, if anything.
    #[serde(default)]
    pub doing: Option<String>,
    /// Why the last thing they were made to do failed, if it did.
    #[serde(default)]
    pub failed: Option<String>,
}

/// How one run command stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommandState {
    pub id: String,
    pub repo: String,
    pub command: String,
    /// Start starts it.
    pub on: bool,
    pub state: RunNow,
    /// Its exit code, when it ended with one other than a stop's.
    #[serde(default)]
    pub code: Option<i32>,
    /// The herdr pane it runs, or ran last, in.
    #[serde(default)]
    pub pane: Option<String>,
}

/// What a run command does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunNow {
    /// It runs in a terminal gerdr didn't start it in.
    Elsewhere,
    /// Not started.
    Idle,
    Starting,
    Running,
    /// Stopped, or killed.
    Stopped,
    /// Ended by itself.
    Ended,
}

impl CommandState {
    /// Whether it runs, or is starting, in its pane.
    pub(crate) fn up(&self) -> bool {
        matches!(self.state, RunNow::Starting | RunNow::Running)
    }

    /// Whether it shows as running: in its pane, or in a terminal gerdr
    /// didn't start it in.
    pub(crate) fn shown_running(&self) -> bool {
        self.up() || self.state == RunNow::Elsewhere
    }
}

/// One command as `Ask::Console` tells it: how it stands, the end of its
/// console's output or why there is none, and what the project's commands
/// are doing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunConsole {
    #[serde(flatten)]
    pub command: CommandState,
    /// The end of its console's output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Why there is no output to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<String>,
    #[serde(default)]
    pub doing: Option<String>,
    #[serde(default)]
    pub failed: Option<String>,
}

/// A command that was started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Run {
    repo: String,
    command: String,
    pane: String,
    /// Unix seconds.
    started: u64,
    /// Its end is not told: it was already, or the user stopped it.
    #[serde(default)]
    quiet: bool,
}

/// What was started of a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Book {
    /// The "Run" workspace of the consoles before ADR 0029, while it is
    /// open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<String>,
    /// By command id.
    runs: BTreeMap<String, Run>,
}

/// How a started command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Now {
    Starting,
    Running,
    /// With its exit code, unless it was killed.
    Ended(Option<i32>),
}

impl Now {
    fn up(self) -> bool {
        !matches!(self, Now::Ended(_))
    }
}

/// The run commands the daemon holds, by project.
#[derive(Default)]
pub(crate) struct Runs {
    books: BTreeMap<String, Book>,
    /// The books on disk were read.
    read: bool,
    /// What is being done of a project, on a thread, as a page says it.
    doing: BTreeMap<String, &'static str>,
    /// Why what was asked last couldn't be done.
    failed: BTreeMap<String, String>,
    /// How they did when the clients were told last.
    told: BTreeMap<String, Vec<Now>>,
    /// The projects a client was told a daemon before this one still stops.
    before: BTreeSet<String>,
}

/// What a page says while a project is being stopped.
const STOPPING: &str = "Stopping the project…";

/// The projects this daemon stops, by id, each with its lock. Apart from
/// `Daemon`, whose lock long work may hold: a start under way looks here
/// whether to end, and a daemon told to quit whether to finish one.
static STOPS: Mutex<BTreeMap<String, Option<ProjectLock>>> = Mutex::new(BTreeMap::new());

fn stops() -> std::sync::MutexGuard<'static, BTreeMap<String, Option<ProjectLock>>> {
    STOPS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this daemon stops a project now.
pub(crate) fn stops_one() -> bool {
    !stops().is_empty()
}

/// Whether this daemon stops project `id` now.
fn stops_it(id: &str) -> bool {
    stops().contains_key(id)
}

impl Runs {
    /// Whether any runs, or is being started or stopped.
    pub fn busy(&self) -> bool {
        stops_one() || !self.doing.is_empty() || self.told.values().flatten().any(|now| now.up())
    }
}

/// The folder of the books, scripts and what they wrote.
fn root() -> PathBuf {
    dirs::state().join("gerdr/runs")
}

/// A command's id: of its repository and its words.
pub(crate) fn id_of(repo: &str, command: &str) -> String {
    let digest = Sha256::digest(format!("{repo}\0{command}"));
    digest[..6].iter().map(|b| format!("{b:02x}")).collect()
}

/// A command as the settings list it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    id: String,
    repo: String,
    command: String,
    /// Whether Start starts it: not one written with a `#`.
    on: bool,
    /// Not started here, it runs in a terminal of its own in its
    /// repository's main worktree: Start leaves it be.
    elsewhere: bool,
}

/// A command, and how it does if it was started.
type Standing = (Listed, Option<(Run, Now)>);

/// What to say of the commands a start of `only`, or of all Start starts,
/// leaves be because a terminal of their own runs them.
fn in_terminals(all: &[Standing], only: Option<&str>) -> Vec<String> {
    (all.iter())
        .filter(|(l, _)| l.elsewhere && only.map_or(l.on, |id| l.id == id))
        .map(|(l, _)| &l.command)
        .map(|c| format!("{c} runs in a terminal already: stop it there first"))
        .collect()
}

fn listed(run: &BTreeMap<String, Vec<String>>) -> Vec<Listed> {
    let mut all: Vec<Listed> = Vec::new();
    for (repo, commands) in run {
        for line in commands {
            let line = line.trim();
            let command = line.trim_start_matches('#').trim();
            let id = id_of(repo, command);
            if command.is_empty() || all.iter().any(|l| l.id == id) {
                continue;
            }
            all.push(Listed {
                id,
                repo: repo.clone(),
                command: command.to_owned(),
                on: !line.starts_with('#'),
                elsewhere: false,
            });
        }
    }
    all
}

/// Each process's folder and its arguments joined by spaces: not those in a
/// feature's sandbox, whose copies of the commands aren't the project's.
fn processes() -> Vec<(PathBuf, String)> {
    (process::list().into_iter())
        .filter(|&pid| !process::environ(pid).is_some_and(|env| sandboxed(&env)))
        .filter_map(|pid| {
            let args = process::args(pid)?;
            let line = args
                .iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ");
            Some((process::cwd(pid)?, line))
        })
        .collect()
}

/// Whether a process's environment `environ` is a feature sandbox's.
fn sandboxed(environ: &[u8]) -> bool {
    let var = format!("{}=", crate::feature::sandbox_run::SANDBOX_VAR);
    (environ.split(|&b| b == 0)).any(|entry| entry.starts_with(var.as_bytes()))
}

/// Whether one of `procs` runs `command` in folder `main`: its arguments
/// are the command's words, after a program's path maybe (`…/celery -A x`).
// shortcut: a command a shell runs as `sh -c "<line>"`, or one quoting
// its words, isn't found; upgrade if such a command shows not started.
fn runs_in(procs: &[(PathBuf, String)], main: &Path, command: &str) -> bool {
    (procs.iter()).any(|(cwd, line)| cwd == main && is_command(line, command))
}

/// Whether arguments `line` are `command`'s words, after a program's path
/// maybe.
pub(crate) fn is_command(line: &str, command: &str) -> bool {
    line == command
        || line.ends_with(&format!(" {command}"))
        || line.ends_with(&format!("/{command}"))
}

/// Project `project`'s run commands, each with the main worktree of its
/// repository, links followed: where a terminal runs one by hand.
pub(crate) fn mains(project: &Project) -> Vec<(PathBuf, String)> {
    let Ok(root) = crate::features::project_root(project) else {
        return Vec::new();
    };
    (listed(&project.workflow.run).into_iter())
        .filter_map(|l| {
            let repo = (root.repos.iter().chain(&root.home)).find(|r| r.name == l.repo)?;
            let main = crate::sys::fs::canonical(&repo.main).unwrap_or_else(|_| repo.main.clone());
            Some((main, l.command))
        })
        .collect()
}

/// The script running `command`, command `id` of those in `dir`. It clears
/// the line that started it off the console, and goes on after Ctrl+C to
/// keep the exit code.
fn script(dir: &Path, id: &str, command: &str) -> String {
    let at = |ext: &str| shell_quote(&dir.join(format!("{id}.{ext}")).to_string_lossy());
    let (pid, exit, temp) = (at("pid"), at("exit"), at("temp"));
    let command = shell_quote(command);
    format!(
        "rm -f {exit}\n\
         echo $$ > {pid}\n\
         trap : INT\n\
         printf '\\033[H\\033[2J\\033[3J\\033[2m$ %s\\033[0m\\n' {command}\n\
         sh -c {command}\n\
         code=$?\n\
         echo $code > {temp} && mv {temp} {exit}\n\
         exit $code\n"
    )
}

/// The command of project `project`'s console whose leading process runs
/// `cmdline` (as a pane's bar reads it), `run` its run commands: none when
/// it isn't one of the consoles' scripts. Its bar and close question name
/// the command, not the script.
// shortcut: a script path with a space doesn't match, if the state folder ever has one.
pub(crate) fn console_command(
    project: &str,
    run: &BTreeMap<String, Vec<String>>,
    cmdline: &str,
) -> Option<String> {
    let script = Path::new(cmdline.strip_prefix("sh ")?);
    let id = script.file_stem()?.to_str()?;
    let ours = script.parent() == Some(&root().join(project))
        && script.extension().is_some_and(|e| e == "sh");
    (ours.then(|| listed(run)).into_iter().flatten())
        .find(|l| l.id == id)
        .map(|l| l.command)
}

fn script_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.sh"))
}

/// How command `id`, started at `started`, does.
fn now(dir: &Path, id: &str, started: u64) -> Now {
    let read = |ext: &str| std::fs::read_to_string(dir.join(format!("{id}.{ext}"))).ok();
    if let Some(code) = read("exit") {
        return Now::Ended(code.trim().parse().ok());
    }
    let Some(pid) = read("pid") else {
        let since = clock::now_secs().saturating_sub(started);
        return match since < STARTS {
            true => Now::Starting,
            false => Now::Ended(None),
        };
    };
    // Its number may be another process's since.
    let script = script_path(dir, id);
    let runs = (pid.trim().parse().ok())
        .and_then(|pid| process::args(Pid(pid)))
        .is_some_and(|args| args.iter().any(|arg| Path::new(arg) == script));
    match runs {
        true => Now::Running,
        false => Now::Ended(None),
    }
}

/// What the end of a command says, if the user is told of it: not of one
/// they stopped or closed.
fn end_said(run: &Run, now: Now) -> Option<String> {
    let Now::Ended(Some(code)) = now else {
        return None;
    };
    (!run.quiet && code != INTERRUPTED)
        .then(|| format!("{} ended with exit code {code}", run.command))
}

/// Why nothing of project `name` runs while its settings file doesn't
/// read (`why`): what it held may be older than what the user saw.
pub(crate) fn unreadable(name: &str, why: &str) -> String {
    format!("{name}'s settings file doesn't read, so none of its commands run. Fix it: {why}")
}

/// The name of a console's tab.
fn tab_name(run: &Listed, several: bool) -> String {
    let name = match several {
        true => format!("{}: {}", run.repo, run.command),
        false => run.command.clone(),
    };
    match name.chars().count() > 28 {
        true => name.chars().take(27).chain(['…']).collect(),
        false => name,
    }
}

/// What the daemon answers of run commands: `done`'s value, or refused
/// and why.
fn answered(done: Result<Value, String>) -> Reply {
    match done {
        Ok(value) => Reply::Done {
            value,
            said: Vec::new(),
            changed: Vec::new(),
        },
        Err(why) => Reply::Refused {
            why,
            level: Level::Warning,
        },
    }
}

fn to_value(answer: &impl Serialize) -> Result<Value, String> {
    serde_json::to_value(answer).map_err(|e| e.to_string())
}

impl Daemon {
    /// Do `ask` of project `project`'s run commands, or say why not.
    pub(crate) fn run_commands(&mut self, project: &str, ask: Ask) -> Reply {
        let done = match ask {
            Ask::Closing { pane } => {
                self.runs_closing(project, &pane);
                Ok(())
            }
            Ask::Moved { from, to } => {
                self.runs_moved(project, &from, &to);
                Ok(())
            }
            Ask::StopProject => self.stop_ask(project),
            ask => self.runs_ask(project, ask),
        };
        answered(done.map(|()| Value::Null))
    }

    /// How project `project`'s run commands stand, or why that isn't known.
    pub(crate) fn run_standing(&mut self, project: &str) -> Reply {
        answered((self.runs_standing(project)).and_then(|s| to_value(&s)))
    }

    /// How command `only` of project `project` stands, with the end of its
    /// console's output, or why that isn't known.
    pub(crate) fn run_console(&mut self, project: &str, only: &str) -> Reply {
        answered((self.runs_console(project, only)).and_then(|c| to_value(&c)))
    }

    /// Project `project` as last read, with its settings file as it is
    /// now: one edited by hand reaches the daemon only at its next tick
    /// (`settings_tick`), and a client asked about what the file says.
    fn runs_project(&mut self, project: &str) -> Result<Project, String> {
        let root = self.data_root();
        let mut held = self.runs_held(project)?;
        match super::settings::read(&root, project) {
            Ok(Some(now)) => now.apply(&mut held),
            Ok(None) => {}
            Err(why) => return Err(unreadable(&held.name, &why)),
        }
        Ok(held)
    }

    /// Project `project` as last read, without its settings file: enough
    /// to stop what runs, which needs no command of the file.
    fn runs_held(&mut self, project: &str) -> Result<Project, String> {
        let engine = self.engine();
        // It reads the list again when it is old.
        engine.session(project);
        Ok((engine.projects.project(project).cloned()).ok_or("The project is gone")?)
    }

    fn book(&mut self, project: &str) -> &mut Book {
        self.runs_read();
        self.runs().books.entry(project.to_owned()).or_default()
    }

    /// Change project `project`'s book, and keep it.
    fn book_change(&mut self, project: &str, change: impl FnOnce(&mut Book)) {
        let book = self.book(project);
        change(book);
        let path = root().join(project).join("book.json");
        let kept = serde_json::to_vec_pretty(book)
            .map_err(|err| err.to_string())
            .and_then(|json| write_atomic(&path, &json).map_err(|err| err.to_string()));
        if let Err(why) = kept {
            tracing::warn!("keeping {}: {why}", path.display());
        }
    }

    /// Read the books on disk, once.
    fn runs_read(&mut self) {
        if std::mem::replace(&mut self.runs().read, true) || self.of_test() {
            return;
        }
        for dir in std::fs::read_dir(root()).into_iter().flatten().flatten() {
            let Ok(project) = dir.file_name().into_string() else {
                continue;
            };
            let path = dir.path().join("book.json");
            let Ok(raw) = std::fs::read(&path) else {
                continue;
            };
            match serde_json::from_slice(&raw) {
                Ok(book) => {
                    self.runs().books.insert(project, book);
                }
                Err(err) => tracing::warn!("run commands: {}: {err}", path.display()),
            }
        }
    }

    /// Project `project` was forgotten: so is what ran of it.
    pub(crate) fn runs_forget(&mut self, project: &str) {
        self.runs_read();
        let runs = self.runs();
        runs.failed.remove(project);
        runs.told.remove(project);
        if runs.books.remove(project).is_some()
            && let Err(err) = std::fs::remove_dir_all(root().join(project))
        {
            tracing::warn!("forgetting what ran of {project}: {err}");
        }
    }

    /// Project `project`'s commands: those its settings list, then those
    /// started that they list no more, with how each does.
    fn runs_all(&mut self, project: &str) -> Result<Vec<Standing>, String> {
        self.runs_of(project, false)
    }

    /// As `runs_all`; when `stopping`, a settings file that doesn't read
    /// leaves only what runs, as stopping it runs nothing.
    fn runs_of(&mut self, project: &str, stopping: bool) -> Result<Vec<Standing>, String> {
        let (listed, held) = match self.runs_project(project) {
            Ok(held) => (listed(&held.workflow.run), Some(held)),
            Err(_) if stopping => (Vec::new(), None),
            Err(why) => return Err(why),
        };
        let dir = root().join(project);
        let mut runs = self.book(project).runs.clone();
        let with_now = |id: &str, run: Run| {
            let now = now(&dir, id, run.started);
            (run, now)
        };
        let mut all: Vec<_> = (listed.into_iter())
            .map(|l| {
                let run = runs.remove(&l.id).map(|run| with_now(&l.id, run));
                (l, run)
            })
            .collect();
        for (id, run) in runs {
            let gone = Listed {
                id: id.clone(),
                repo: run.repo.clone(),
                command: run.command.clone(),
                on: false,
                elsewhere: false,
            };
            let run = with_now(&id, run);
            if run.1.up() {
                all.push((gone, Some(run)));
            }
        }
        let down: Vec<usize> = (0..all.len())
            .filter(|&n| !all[n].1.as_ref().is_some_and(|(_, now)| now.up()))
            .collect();
        if let Some(held) = held.filter(|_| !down.is_empty())
            && let Ok(root) = crate::features::project_root(&held)
        {
            let procs = processes();
            for n in down {
                let l = &mut all[n].0;
                let main = (root.repos.iter().chain(&root.home)).find(|r| r.name == l.repo);
                // A process's folder has its links followed.
                let main = main
                    .map(|r| crate::sys::fs::canonical(&r.main).unwrap_or_else(|_| r.main.clone()));
                l.elsewhere = main.is_some_and(|main| runs_in(&procs, &main, &l.command));
            }
        }
        Ok(all)
    }

    fn runs_standing(&mut self, project: &str) -> Result<RunStanding, String> {
        let commands = (self.runs_all(project)?.into_iter())
            .map(|(l, run)| {
                let (state, code) = match run.as_ref().map(|(_, now)| *now) {
                    _ if l.elsewhere => (RunNow::Elsewhere, None),
                    None => (RunNow::Idle, None),
                    Some(Now::Starting) => (RunNow::Starting, None),
                    Some(Now::Running) => (RunNow::Running, None),
                    Some(Now::Ended(None | Some(INTERRUPTED))) => (RunNow::Stopped, None),
                    Some(Now::Ended(code)) => (RunNow::Ended, code),
                };
                CommandState {
                    id: l.id,
                    repo: l.repo,
                    command: l.command,
                    on: l.on,
                    state,
                    code,
                    pane: run.map(|(run, _)| run.pane),
                }
            })
            .collect();
        let doing = self.runs_doing(project);
        let runs = self.runs();
        Ok(RunStanding {
            commands,
            doing: doing.map(str::to_owned),
            failed: runs.failed.get(project).cloned(),
        })
    }

    /// Command `only` of project `project` as `runs_standing` tells it,
    /// with the end of its console's output as `text`, or why there is
    /// none as `gone`, and what the project's commands are doing.
    fn runs_console(&mut self, project: &str, only: &str) -> Result<RunConsole, String> {
        let standing = self.runs_standing(project)?;
        let command = (standing.commands.into_iter().find(|c| c.id == only))
            .ok_or("No such command")?;
        let session = self.runs_held(project)?.session;
        let read = match &command.pane {
            _ if command.state == RunNow::Elsewhere => {
                Err("gerdr didn't start it: its output is in the terminal it runs in".to_owned())
            }
            Some(pane) => console(&session, pane, CONSOLE_LINES),
            None => Err("It wasn't started yet".to_owned()),
        };
        let (text, gone) = match read {
            Ok(text) => (Some(text), None),
            // herdr not running, most often: the project is stopped.
            Err(why) if herdr::is_running(&session) => (None, Some(why)),
            Err(_) => (None, Some("The project is stopped".to_owned())),
        };
        Ok(RunConsole {
            command,
            text,
            gone,
            doing: standing.doing,
            failed: standing.failed,
        })
    }

    /// What is being done of project `project`, as a page says it.
    fn runs_doing(&mut self, project: &str) -> Option<&'static str> {
        if stops_it(project) {
            return Some(STOPPING);
        }
        if !self.of_test() && lock::is_stopping(project) {
            self.runs().before.insert(project.to_owned());
            return Some(STOPPING);
        }
        self.runs().doing.get(project).copied()
    }

    /// What works at project `project` on a thread.
    fn runs_worker(&mut self, project: &str) -> Result<Worker, String> {
        let daemon = (self.homes().daemon.upgrade()).ok_or("The flow daemon isn't up yet")?;
        Ok(Worker {
            daemon,
            project: project.to_owned(),
        })
    }

    /// Stop project `project`, or join the stop under way. What is being
    /// started of it is started no further, and waited for on the thread.
    fn stop_ask(&mut self, project: &str) -> Result<(), String> {
        self.runs_held(project)?;
        if self.runs_doing(project) == Some(STOPPING) {
            return Ok(());
        }
        let worker = self.runs_worker(project)?;
        let lock = lock::stopping(project)
            .map_err(|why| format!("Couldn't mark the project as stopping: {why}"))?;
        stops().insert(project.to_owned(), lock);
        let spawned = std::thread::Builder::new()
            .name("project stop".into())
            .spawn(move || {
                let end = worker.stop_project();
                let notified = worker.with(|daemon| daemon.stop_ended(&worker.project, end));
                flow::left(notified);
            });
        if let Err(err) = spawned {
            stops().remove(project);
            return Err(format!("Couldn't start the work: {err}"));
        }
        self.runs().failed.remove(project);
        self.runs_tell(project);
        Ok(())
    }

    /// Stopping project `project` ended as `end` says: every client is told;
    /// with no window there, the user is, of what went wrong. Whether they
    /// were.
    fn stop_ended(&mut self, project: &str, end: StopEnd) -> bool {
        // Let go of first: a window told opens the project if it waits.
        stops().remove(project);
        let why = end.why.clone();
        if let Some(why) = &why {
            tracing::warn!("stopping {project}: {why}");
            self.runs().failed.insert(project.to_owned(), why.clone());
        }
        self.runs_tell(project);
        self.tell_everyone(Reply::ProjectStopped {
            project: project.to_owned(),
            end,
        });
        let Some(why) = why.filter(|_| !self.has_desktop()) else {
            return false;
        };
        self.notify_at(
            project,
            &format!("stop:{project}"),
            &format!("/go?p={}", crate::phone::encode(project)),
            &why,
        );
        true
    }

    fn runs_ask(&mut self, project: &str, ask: Ask) -> Result<(), String> {
        let stopping = matches!(ask, Ask::Stop { .. });
        let all = self.runs_of(project, stopping)?;
        if let Some(doing) = self.runs_doing(project) {
            return Err(format!("Wait until this is done: {doing}"));
        }
        let only: Vec<&String> = match &ask {
            Ask::Start { only, .. } | Ask::Stop { only } => only.iter().collect(),
            Ask::Restart { only } => vec![only],
            Ask::Restarts { only } => only.iter().collect(),
            Ask::StopProject
            | Ask::Closing { .. }
            | Ask::Moved { .. } => Vec::new(),
        };
        if (only.iter()).any(|id| !all.iter().any(|(l, _)| l.id == **id)) {
            return Err("That command is gone: look again".into());
        }
        let worker = self.runs_worker(project)?;
        let doing = match &ask {
            Ask::Start { .. } => "Starting…",
            Ask::Restart { .. } | Ask::Restarts { .. } => "Restarting…",
            Ask::Stop { .. }
            | Ask::StopProject
            | Ask::Closing { .. }
            | Ask::Moved { .. } => "Stopping…",
        };
        std::thread::Builder::new()
            .name("run commands".into())
            .spawn(move || {
                let end = match ask {
                    Ask::Start { only, hook } => worker.start(only.as_deref(), hook),
                    Ask::Stop { only } => worker.stop(only.as_deref()),
                    Ask::Restart { only } => worker.restart(&[only]),
                    Ask::Restarts { only } => worker.restart(&only),
                    Ask::StopProject | Ask::Closing { .. } | Ask::Moved { .. } => Ok(()),
                };
                worker.with(|daemon| {
                    let project = &worker.project;
                    daemon.runs().doing.remove(project);
                    if let Err(why) = end {
                        tracing::warn!("running {project}: {why}");
                        // Cut off by a stop: that says how it went.
                        if stops_it(project) {
                            return;
                        }
                        daemon.runs().failed.insert(project.clone(), why);
                    }
                    daemon.runs_tell(project);
                });
            })
            .map_err(|err| format!("Couldn't start the work: {err}"))?;
        // The thread waits for the daemon, which is held here.
        let runs = self.runs();
        runs.doing.insert(project.to_owned(), doing);
        runs.failed.remove(project);
        self.runs_tell(project);
        Ok(())
    }

    /// Herdr pane `pane` closes: what ran in it ends untold, and its
    /// command gets a pane anew when it starts again.
    fn runs_closing(&mut self, project: &str, pane: &str) {
        if (self.book(project).runs.values()).any(|run| run.pane == pane) {
            self.book_change(project, |book| book.runs.retain(|_, run| run.pane != pane));
        }
    }

    /// Herdr pane `from` is `to` now: its command goes with it.
    fn runs_moved(&mut self, project: &str, from: &str, to: &str) {
        if (self.book(project).runs.values()).any(|run| run.pane == from) {
            self.book_change(project, |book| {
                for run in book.runs.values_mut().filter(|run| run.pane == from) {
                    run.pane = to.to_owned();
                }
            });
        }
    }

    /// Have the pages showing project `project` look again.
    fn runs_tell(&mut self, project: &str) {
        self.tell_everyone(Reply::Project {
            project: project.to_owned(),
        });
    }

    /// Look at what runs: tell of what ended, and the pages of any change.
    pub(crate) fn runs_tick(&mut self) {
        if self.of_test() {
            return;
        }
        self.runs_read();
        for project in self.runs().before.clone() {
            if !lock::is_stopping(&project) {
                self.runs().before.remove(&project);
                self.engine().projects_changed();
                self.runs_tell(&project);
            }
        }
        for (project, book) in self.runs().books.clone() {
            let dir = root().join(&project);
            let states: Vec<Now> = (book.runs.iter())
                .map(|(id, run)| now(&dir, id, run.started))
                .collect();
            let ended: Vec<(&String, &Run, Now)> = (book.runs.iter().zip(&states))
                .filter(|((_, run), now)| !run.quiet && !now.up())
                .map(|((id, run), now)| (id, run, *now))
                .collect();
            for (id, run, now) in &ended {
                if let Some(said) = end_said(run, *now) {
                    self.notify_at(
                        &project,
                        &format!("run:{project}/{id}"),
                        &format!(
                            "/go?p={}&run={}",
                            crate::phone::encode(&project),
                            crate::phone::encode(id)
                        ),
                        &said,
                    );
                }
            }
            if !ended.is_empty() {
                let ids: Vec<String> = ended.iter().map(|(id, _, _)| (*id).clone()).collect();
                self.book_change(&project, |book| {
                    for id in ids {
                        if let Some(run) = book.runs.get_mut(&id) {
                            run.quiet = true;
                        }
                    }
                });
            }
            if let Some(old) = &book.workspace {
                let of_old = format!("{old}:");
                let up = (book.runs.values().zip(&states))
                    .any(|(run, now)| now.up() && run.pane.starts_with(&of_old));
                if !up {
                    self.runs_close_old(&project, old);
                }
            }
            if self.runs().told.get(&project) != Some(&states) {
                self.runs().told.insert(project.clone(), states);
                self.runs_tell(&project);
            }
        }
    }

    /// Close project `project`'s "Run" workspace `old` of before ADR 0029,
    /// nothing of it running now.
    fn runs_close_old(&mut self, project: &str, old: &str) {
        let session = self.runs_held(project).map(|p| p.session);
        if let Ok(session) = session.as_deref()
            && herdr::is_running(session)
        {
            let mut herdr = Herdr::on_socket(herdr::socket_path(session));
            if is_consoles(&mut herdr, old) {
                for pane in herdr.pane_list(old).unwrap_or_default() {
                    if let Err(why) = herdr.pane_close(&pane.pane_id) {
                        tracing::warn!("closing the Run workspace of {project}: {why}");
                    }
                }
            }
        }
        self.book_change(project, |book| book.workspace = None);
    }
}

/// What starts and stops a project's commands, on a thread.
struct Worker {
    daemon: Arc<Mutex<Daemon>>,
    project: String,
}

impl Worker {
    /// Do `f` in the daemon.
    fn with<R>(&self, f: impl FnOnce(&mut Daemon) -> R) -> R {
        f(&mut self.daemon.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn dir(&self) -> PathBuf {
        root().join(&self.project)
    }

    /// Why nothing is started while the project is being stopped.
    fn not_stopping(&self) -> Result<(), String> {
        match stops_it(&self.project) {
            true => Err("the project is being stopped".into()),
            false => Ok(()),
        }
    }

    /// Start command `only`, or all Start starts; the start commands first
    /// (`hook`), if none runs yet.
    fn start(&self, only: Option<&str>, hook: bool) -> Result<(), String> {
        let (project, all, display) = self.with(|d| {
            let project = d.runs_project(&self.project)?;
            let display = d.engine().shown_on();
            Ok::<_, String>((project, d.runs_all(&self.project)?, display))
        })?;
        let up = |(l, run): &Standing| l.elsewhere || run.as_ref().is_some_and(|(_, now)| now.up());
        let first = !all.iter().any(up);
        let several = all.iter().any(|(l, _)| l.repo != all[0].0.repo);
        let wanted: Vec<&Listed> = (all.iter())
            .filter(|s| !up(s) && only.map_or(s.0.on, |id| s.0.id == id))
            .map(|(l, _)| l)
            .collect();
        // Ones a terminal runs aren't passed over in silence.
        let mut problems = in_terminals(&all, only);
        if wanted.is_empty() {
            return match problems.is_empty() {
                true => Ok(()),
                false => Err(problems.join(" · ")),
            };
        }
        self.not_stopping()?;
        // The commands a yes trusted, not ones changed since it.
        if !super::trust::trusted(&project) {
            return Err(format!("{}'s commands changed: look again", project.name));
        }
        if hook && first
            && let Some(ready) = hooks::ready(&project, Hook::BeforeStart, None)?
        {
            let ended = || stops_it(&self.project);
            hooks::run_of(&project.id, Hook::BeforeStart, &ready, ended)
                .map_err(|why| format!("The start commands failed: {why}"))?;
            self.not_stopping()?;
        }
        let repos = crate::features::project_root(&project)?;
        let mut preps = Vec::new();
        let mut consoles = Consoles::open(&project.session, &display)?;
        for l in wanted {
            if stops_it(&self.project) {
                break;
            }
            let repo = (repos.repos.iter().chain(&repos.home)).find(|r| r.name == l.repo);
            let Some(main) = repo.map(|r| r.main.as_path()) else {
                problems.push(format!("No repository {} here: {}", l.repo, l.command));
                continue;
            };
            match self.ready(&mut consoles, &project, l, main, &tab_name(l, several)) {
                Ok(pane) => preps.push(prep(&project.workspaces, pane, main, &self.dir(), l)),
                Err(why) => problems.push(format!("Couldn't start {}: {why}", l.command)),
            }
        }
        prepare::spawn_prepare(consoles.herdr.socket().to_path_buf(), preps);
        match problems.is_empty() {
            true => Ok(()),
            false => Err(problems.join(" · ")),
        }
    }

    /// Command `l`'s pane, its repository's main worktree `main`, with
    /// its script: noted as started.
    fn ready(
        &self,
        consoles: &mut Consoles,
        project: &Project,
        l: &Listed,
        main: &Path,
        tab: &str,
    ) -> Result<String, String> {
        let was = self.with(|d| {
            let book = d.book(&self.project);
            book.runs.get(&l.id).map(|run| run.pane.clone())
        });
        let dir = self.dir();
        let script = script_path(&dir, &l.id);
        let found = consoles.its_pane(project, l, main, was.as_deref(), &script)?;
        let pane = match found {
            Some(pane) => pane,
            None => consoles.new_tab(project, l, main, tab)?,
        };
        std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
        for ext in ["pid", "exit"] {
            let _ = std::fs::remove_file(dir.join(format!("{}.{ext}", l.id)));
        }
        std::fs::write(&script, self::script(&dir, &l.id, &l.command))
            .map_err(|err| err.to_string())?;
        self.with(|d| {
            d.book_change(&self.project, |book| {
                let run = Run {
                    repo: l.repo.clone(),
                    command: l.command.clone(),
                    pane: pane.clone(),
                    started: clock::now_secs(),
                    quiet: false,
                };
                book.runs.insert(l.id.clone(), run);
            });
        });
        Ok(pane)
    }

    /// Press Ctrl+C on command `only`, or on all that run.
    fn stop(&self, only: Option<&str>) -> Result<(), String> {
        let (project, up) = self.with(|d| {
            let mut up = d.runs_of(&self.project, true)?;
            up.retain(|(l, run)| {
                run.as_ref().is_some_and(|(_, now)| now.up()) && only.is_none_or(|id| l.id == id)
            });
            d.book_change(&self.project, |book| {
                for (l, _) in &up {
                    if let Some(run) = book.runs.get_mut(&l.id) {
                        run.quiet = true;
                    }
                }
            });
            Ok::<_, String>((d.runs_held(&self.project)?, up))
        })?;
        let mut herdr = Herdr::on_socket(herdr::socket_path(&project.session));
        let mut problems = Vec::new();
        for (l, run) in up {
            let Some((run, _)) = run else { continue };
            if let Err(why) = herdr.send_keys(&run.pane, &["ctrl+c"]) {
                problems.push(format!("Couldn't stop {}: {why}", l.command));
            }
        }
        match problems.is_empty() {
            true => Ok(()),
            false => Err(problems.join(" · ")),
        }
    }

    /// Wait until command `only`, or each, ended: whether they did.
    fn stopped(&self, only: Option<&str>, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        loop {
            let up = self.with(|d| {
                d.runs_of(&self.project, true).is_ok_and(|all| {
                    all.iter().any(|(l, run)| {
                        run.as_ref().is_some_and(|(_, now)| now.up())
                            && only.is_none_or(|id| l.id == id)
                    })
                })
            });
            if !up || Instant::now() >= deadline {
                return !up;
            }
            std::thread::sleep(POLL);
        }
    }

    /// Stop each of `only`, then start each that stopped.
    fn restart(&self, only: &[String]) -> Result<(), String> {
        let mut problems = Vec::new();
        for id in only {
            if let Err(why) = self.stop(Some(id)) {
                problems.push(why);
            }
        }
        for id in only {
            let done = match self.stopped(Some(id), STOP_WAIT) {
                true => self.start(Some(id), false),
                false => Err(format!("{} didn't stop, so it wasn't started again", self.named(id))),
            };
            if let Err(why) = done {
                problems.push(why);
            }
        }
        match problems.is_empty() {
            true => Ok(()),
            false => Err(problems.join(" · ")),
        }
    }

    /// Command `id`'s words, for a message.
    fn named(&self, id: &str) -> String {
        let all = self.with(|d| d.runs_of(&self.project, true)).unwrap_or_default();
        (all.into_iter().find(|(l, _)| l.id == id)).map_or_else(|| "It".into(), |(l, _)| l.command)
    }

    /// Stop the project, the one way it is stopped (ADR 0043): its commands
    /// first, as they may have something to put away, its session, then its
    /// stop commands.
    fn stop_project(&self) -> StopEnd {
        // A start under way ends first (`not_stopping`).
        while self.with(|d| d.runs().doing.contains_key(&self.project)) {
            std::thread::sleep(POLL);
        }
        match self.stop_session() {
            Err(why) => StopEnd {
                stopped: false,
                why: Some(why),
            },
            Ok(held) => StopEnd {
                stopped: true,
                why: self.run_stop_commands(held).err(),
            },
        }
    }

    /// The first half of `stop_project`: the project as held, its session
    /// stopped.
    fn stop_session(&self) -> Result<Project, String> {
        if let Err(why) = self.stop(None) {
            tracing::warn!("stopping {}: {why}", self.project);
        }
        self.stopped(None, PROJECT_STOP_WAIT);
        let held = self.with(|d| d.runs_held(&self.project))?;
        herdr::stop_server(&held.session)
            .map_err(|why| format!("Couldn't stop {}: {why}", held.name))?;
        // Gone, not only told to: a window waiting opens it anew right after.
        let deadline = Instant::now() + PROJECT_STOP_WAIT;
        while herdr::is_running(&held.session) && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        // A window starting on its own isn't to open it.
        if let Err(why) = self.keep_stopped() {
            tracing::warn!("keeping that {} was stopped: {why}", self.project);
        }
        Ok(held)
    }

    /// Run the stop commands of the project, `held` as last read, as its
    /// settings file says now.
    fn run_stop_commands(&self, held: Project) -> Result<(), String> {
        let (project, unread) = match self.with(|d| d.runs_project(&self.project)) {
            Ok(project) => (project, None),
            Err(why) => (held, Some(why)),
        };
        let Some(ready) = hooks::ready(&project, Hook::AfterStop, unread)? else {
            return Ok(());
        };
        hooks::run_of(&project.id, Hook::AfterStop, &ready, || false)
            .map_err(|why| format!("{}'s stop commands failed: {why}", project.name))
    }

    /// Keep that the project is stopped. A window that quits saves it at the
    /// same time: its save wins, and this one is done again.
    fn keep_stopped(&self) -> Result<(), String> {
        let mut kept = self.save_stopped();
        for _ in 0..3 {
            if kept.is_ok() {
                break;
            }
            std::thread::sleep(POLL);
            kept = self.save_stopped();
        }
        kept
    }

    fn save_stopped(&self) -> Result<(), String> {
        let (mut project, seen) = super::read_saved(&self.project)?;
        project.state = RunState::Stopped;
        let save = Save {
            project: Box::new(project),
            changed: vec!["state".into()],
            seen: Some(seen),
        };
        match flow::keep(&Request::SaveProject { save })? {
            Kept::Saved => {
                // As a save over the socket is: the window and the web see it.
                self.with(|d| {
                    d.engine().projects_changed();
                    d.tell_everyone(flow::Reply::Project {
                        project: self.project.clone(),
                    });
                });
                Ok(())
            }
            Kept::Edited => Err("its file was edited".into()),
        }
    }
}

/// What the shell of `pane` gets to run command `l` in `main`, a
/// repository's main worktree.
fn prep(workspaces: &[WorkspaceRecord], pane: String, main: &Path, dir: &Path, l: &Listed) -> Prep {
    let venv = (workspaces.iter().find(|w| w.dir == main)).map(|w| w.venv.clone());
    let script = shell_quote(&script_path(dir, &l.id).to_string_lossy());
    Prep::new_pane(
        pane,
        main.to_path_buf(),
        main.to_path_buf(),
        venv.unwrap_or_default(),
        Some((main.to_path_buf(), Some(format!("sh {script}")))),
    )
}

/// The panes of a project's session the commands run in.
struct Consoles {
    herdr: Herdr,
    env: Value,
    /// Waiting for a workspace herdr brings back gave up once: it doesn't
    /// wait again.
    waited: bool,
}

impl Consoles {
    /// In `session`, started if it doesn't run.
    fn open(session: &str, display: &Display) -> Result<Self, String> {
        let theme = match display.dark {
            true => Theme::Dark,
            false => Theme::Light,
        };
        let wayland = std::ffi::OsString::from(&display.wayland);
        let x = display.x.as_ref().map(std::ffi::OsString::from);
        let (herdr, _) = Herdr::connect_or_start(session, &wayland, x.as_deref(), theme)?;
        let env = herdr.pane_env(&wayland, x.as_deref(), theme);
        Ok(Self {
            herdr,
            env,
            waited: false,
        })
    }

    /// Command `l`'s pane, at its shell: the one it ran in last (`was`),
    /// else the one the window's record gives it (see `bound_record`).
    /// `None` when it has none; why not, when something else runs there.
    fn its_pane(
        &mut self,
        project: &Project,
        l: &Listed,
        main: &Path,
        was: Option<&str>,
        script: &Path,
    ) -> Result<Option<String>, String> {
        let found = match was.and_then(|was| self.booked(project, l, was)) {
            Some(pane) => Some(pane),
            None => self.recorded(project, l, main, script),
        };
        let Some(pane) = found else {
            return Ok(None);
        };
        let info = self.herdr.process_info(&pane);
        match prepare::step(&info) {
            Step::Send | Step::Wait => Ok(Some(pane)),
            Step::Drop => Ok(None),
            Step::Busy => Err(format!("its pane runs {}", busy_with(&info))),
        }
    }

    /// Pane `was`, where command `l` ran last, if it is still one of
    /// project `project`'s. One in the "Run" workspace of before ADR 0029
    /// closes: the command goes to a pane of its own.
    fn booked(&mut self, project: &Project, l: &Listed, was: &str) -> Option<String> {
        // A herdr that just started may bring its workspace back late: a
        // pane's id leads with its workspace's.
        let mut pane = self.herdr.pane_info(was);
        if pane.is_err()
            && let Some((ws, _)) = was.split_once(':')
            && self.comes_back(ws)
        {
            pane = self.herdr.pane_info(was);
        }
        let pane = pane.ok()?;
        if is_consoles(&mut self.herdr, &pane.workspace_id) {
            if prepare::step(&self.herdr.process_info(was)) == Step::Send
                && let Err(why) = self.herdr.pane_close(was)
            {
                tracing::warn!("closing a console of the Run workspace: {why}");
            }
            return None;
        }
        // herdr may have given the id to a pane of no project of gerdr's.
        // shortcut: a workspace of the project the window hasn't recorded
        // yet is known only by the repository's name as its label.
        let ws = pane.workspace_id.as_str();
        let ours = (project.workspaces.iter()).any(|w| w.herdr_id.as_deref() == Some(ws))
            || self.herdr.workspace_get(ws).is_ok_and(|w| w.label == l.repo);
        ours.then_some(pane.pane_id)
    }

    /// The pane the window's record of `project` gives command `l` (see
    /// `bound_record`), by its id, else by its place.
    fn recorded(
        &mut self,
        project: &Project,
        l: &Listed,
        main: &Path,
        script: &Path,
    ) -> Option<String> {
        let (ws, record) = bound_record(&project.workspaces, main, script, l)?;
        let id = ws.herdr_id.as_deref()?;
        if !self.comes_back(id) {
            return None;
        }
        let panes = self.herdr.pane_list(id).ok()?;
        if panes.iter().any(|p| p.pane_id == record.pane_id) {
            return Some(record.pane_id.clone());
        }
        let tab = self.herdr.tab_list(id).ok()?.get(record.tab)?.clone();
        let taken = |id: &str| ws.panes.iter().any(|r| r.pane_id == id);
        (panes.iter().filter(|p| p.tab_id == tab))
            .nth(record.index)
            .filter(|p| !taken(&p.pane_id))
            .map(|p| p.pane_id.clone())
    }

    /// Whether herdr workspace `id` is there, waiting a while for a herdr
    /// that just started to bring it back.
    fn comes_back(&mut self, id: &str) -> bool {
        let deadline = Instant::now() + COMES_BACK;
        loop {
            if self.herdr.workspace_get(id).is_ok() {
                return true;
            }
            if self.waited || Instant::now() >= deadline {
                self.waited = true;
                return false;
            }
            std::thread::sleep(POLL);
        }
    }

    /// A new tab named `tab` for command `l`, in its repository's
    /// workspace, else the project's home one, else a workspace on its
    /// folder (one made before for another command, or a new one named by
    /// the repository).
    fn new_tab(
        &mut self,
        project: &Project,
        l: &Listed,
        main: &Path,
        tab: &str,
    ) -> Result<String, String> {
        let home = super::home::dir(project);
        let mut target = None;
        for dir in [main, home.as_path()] {
            let ws = (project.workspaces.iter())
                .find(|w| same_dir(&w.dir, dir))
                .and_then(|w| w.herdr_id.clone());
            if let Some(id) = ws.filter(|id| self.comes_back(id)) {
                target = Some(id);
                break;
            }
        }
        if target.is_none() {
            let all = self.herdr.workspace_list().unwrap_or_default();
            target = (all.into_iter())
                .find(|w| w.label != WORKSPACE && w.dir().is_some_and(|dir| same_dir(&dir, main)))
                .map(|w| w.workspace_id);
        }
        if let Some(ws) = target {
            let pane = (self.herdr).tab_create(&ws, main, Some(tab), &self.env)?;
            return Ok(pane.pane_id);
        }
        // Marked as a project's, on its folder: a window shows it as one.
        let pane = (self.herdr).workspace_create(main, &l.repo, true, &self.env)?;
        if let Err(why) = self.herdr.tab_rename(&pane.tab_id, tab) {
            tracing::warn!("naming a command's tab: {why}");
        }
        Ok(pane.pane_id)
    }
}

/// What runs in a pane in front of its shell, by its name.
fn busy_with(info: &Result<herdr::ProcessInfo, String>) -> String {
    (info.as_ref().ok())
        .and_then(|info| {
            let group = info.foreground_process_group_id?;
            info.foreground_processes.iter().find(|p| p.pid == group)
        })
        .map_or_else(|| "something else".to_owned(), |p| p.name.clone())
}

/// Whether folders `a` and `b` are one, links followed.
fn same_dir(a: &Path, b: &Path) -> bool {
    let canonical = |p: &Path| crate::sys::fs::canonical(p).unwrap_or_else(|_| p.to_path_buf());
    a == b || canonical(a) == canonical(b)
}

/// The workspace record and the pane record that command `l` sticks to by
/// the window's record: in the workspace of its main worktree `main`, the
/// pane the shared file gives it; else any pane that ran its `script`.
fn bound_record<'a>(
    workspaces: &'a [WorkspaceRecord],
    main: &Path,
    script: &Path,
    l: &Listed,
) -> Option<(&'a WorkspaceRecord, &'a PaneRecord)> {
    let shared = (workspaces.iter())
        .filter(|w| same_dir(&w.dir, main))
        .find_map(|w| {
            let pane = (w.panes.iter()).find(|p| p.shared.as_deref() == Some(&l.command))?;
            Some((w, pane))
        });
    let script = script.to_string_lossy();
    let ran = |p: &PaneRecord| {
        let last = p.last.as_ref().map(|c| c.command.as_str());
        [p.command.as_deref(), last]
            .into_iter()
            .flatten()
            .any(|c| c.contains(&*script))
    };
    shared.or_else(|| {
        workspaces
            .iter()
            .find_map(|w| Some((w, w.panes.iter().find(|p| ran(p))?)))
    })
}

/// The command of project `project` that the window's record of herdr pane
/// `pane`, in workspace record `ws`, gives it (see `bound_record`): its id.
#[cfg(feature = "desktop")]
pub(crate) fn bound_id(project: &Project, ws: &WorkspaceRecord, pane: &PaneRecord) -> Option<String> {
    let repos = crate::features::project_root(project).ok()?;
    let dir = root().join(&project.id);
    (listed(&project.workflow.run).into_iter()).find_map(|l| {
        let repo = (repos.repos.iter().chain(&repos.home)).find(|r| r.name == l.repo)?;
        let found = bound_record(std::slice::from_ref(ws), &repo.main, &script_path(&dir, &l.id), &l)?;
        (found.1.pane_id == pane.pane_id).then_some(l.id)
    })
}

/// Whether herdr workspace `id` is the consoles'.
fn is_consoles(herdr: &mut Herdr, id: &str) -> bool {
    herdr
        .workspace_get(id)
        .is_ok_and(|ws| ws.label == WORKSPACE)
}

/// The last lines of command pane `pane`, with their colours: a page asks
/// only of the pane a command's book gives.
fn console(session: &str, pane: &str, lines: usize) -> Result<String, String> {
    let mut herdr = Herdr::on_socket(herdr::socket_path(session));
    if herdr.pane_info(pane).is_err() {
        return Err("Its pane is gone".into());
    }
    let text = herdr.pane_styled(pane, lines)?;
    match text.trim().is_empty() {
        // An app on the alternate screen has no scrollback: its screen.
        true => herdr.pane_screen_styled(pane, lines),
        false => Ok(text),
    }
}

#[cfg(test)]
mod tests {
    fn workspace(dir: &str, panes: serde_json::Value) -> super::WorkspaceRecord {
        let record = serde_json::json!({
            "id": dir, "herdr_id": dir, "label": dir, "kind": "project",
            "dir": dir, "venv": "auto", "tabs": [], "panes": panes,
        });
        serde_json::from_value(record).expect("a workspace record")
    }

    #[test]
    fn a_stop_waits_for_the_start_under_way_and_tells_every_client_how_it_ended() {
        use std::io::{BufRead, BufReader};
        let id = "stop-once-test";
        let tmp = TempDir::new();
        let (mut daemon, client) = Daemon::in_test(tmp.0.clone());
        let mut project = Project::new(id.into(), "Shop".into());
        project.after_stop = "make down".into();
        daemon.engine().projects.projects.push(project);
        let daemon = Arc::new(Mutex::new(daemon));
        let ask = |ask| daemon.lock().unwrap().run_commands(id, ask);
        let start = || Ask::Start { only: None, hook: true };
        {
            let mut held = daemon.lock().unwrap();
            held.homes().daemon = Arc::downgrade(&daemon);
            held.runs().doing.insert(id.into(), "Starting…");
        }
        assert!(matches!(ask(Ask::StopProject), Reply::Done { .. }));
        // Joined.
        assert!(matches!(ask(Ask::StopProject), Reply::Done { .. }));
        let Reply::Refused { why, .. } = ask(start()) else {
            panic!("started while it stops");
        };
        assert_eq!(why, format!("Wait until this is done: {STOPPING}"));
        std::thread::sleep(POLL * 3);
        assert!(stops_it(id), "it didn't wait for the start under way");
        daemon.lock().unwrap().runs().doing.remove(id);
        client.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let end = (BufReader::new(client).lines())
            .find_map(|line| match serde_json::from_str(&line.unwrap()) {
                Ok(Reply::ProjectStopped { project, end }) if project == id => Some(end),
                _ => None,
            })
            .unwrap();
        assert!(end.stopped);
        let why = end.why.unwrap();
        assert!(why.starts_with("Didn't run Shop's stop commands"), "{why}");
        assert!(!stops_it(id));
        if let Some(dir) = lock::dir() {
            let _ = std::fs::remove_file(dir.join(format!("{id}.stopping.lock")));
        }
    }

    #[test]
    fn how_commands_stand_reads_back_with_the_same_words() {
        use super::{CommandState, RunConsole, RunNow, RunStanding};
        let command = |state| CommandState {
            id: "c1".into(),
            repo: "api".into(),
            command: "make".into(),
            on: true,
            state,
            code: None,
            pane: Some("p1".into()),
        };
        let standing = RunStanding {
            commands: vec![command(RunNow::Running)],
            doing: None,
            failed: Some("no".into()),
        };
        let value = serde_json::to_value(&standing).unwrap();
        assert_eq!(
            value["commands"][0],
            serde_json::json!({"id": "c1", "repo": "api", "command": "make", "on": true,
                "state": "running", "code": null, "pane": "p1"})
        );
        assert_eq!(value["doing"], serde_json::Value::Null);
        assert_eq!(serde_json::from_value::<RunStanding>(value).unwrap(), standing);
        // A console's answer: the command's keys at the top, no output.
        let console = RunConsole {
            command: command(RunNow::Elsewhere),
            text: None,
            gone: Some("gone".into()),
            doing: None,
            failed: None,
        };
        let value = serde_json::to_value(&console).unwrap();
        assert_eq!(value["state"], "elsewhere");
        assert!(value.get("text").is_none() && value["doing"].is_null(), "{value}");
        assert_eq!(serde_json::from_value::<RunConsole>(value).unwrap(), console);
        for (state, up, shown) in [
            (RunNow::Elsewhere, false, true),
            (RunNow::Idle, false, false),
            (RunNow::Starting, true, true),
            (RunNow::Running, true, true),
            (RunNow::Stopped, false, false),
            (RunNow::Ended, false, false),
        ] {
            assert_eq!(command(state).up(), up, "{state:?}");
            assert_eq!(command(state).shown_running(), shown, "{state:?}");
        }
    }

    fn one(repo: &str, command: &str) -> super::Listed {
        super::Listed {
            id: super::id_of(repo, command),
            repo: repo.into(),
            command: command.into(),
            on: true,
            elsewhere: false,
        }
    }

    #[test]
    fn a_start_names_the_asked_commands_a_terminal_runs() {
        let mut api = one("api", "./runlocal.sh");
        api.elsewhere = true;
        let mut off = one("api", "make docs");
        (off.on, off.elsewhere) = (false, true);
        let web = one("web", "npm start");
        let all = vec![(api.clone(), None), (off.clone(), None), (web.clone(), None)];
        let said = |only| super::in_terminals(&all, only);
        assert_eq!(said(None), ["./runlocal.sh runs in a terminal already: stop it there first"]);
        assert_eq!(said(Some(&off.id)), ["make docs runs in a terminal already: stop it there first"]);
        assert!(said(Some(&web.id)).is_empty());
    }

    #[test]
    fn a_command_sticks_to_the_pane_the_shared_file_gives_it_in_its_workspace() {
        use std::path::Path;
        let api = workspace(
            "/w/api",
            serde_json::json!([
                { "pane_id": "w3:p1", "shared": "shell" },
                { "pane_id": "w3:p2", "shared": "./runlocal.sh" },
            ]),
        );
        let other = workspace(
            "/w/web",
            serde_json::json!([{ "pane_id": "w5:p1", "shared": "./runlocal.sh" }]),
        );
        let all = [other, api];
        let script = Path::new("/state/runs/p/x.sh");
        let l = one("api", "./runlocal.sh");
        let (ws, pane) = super::bound_record(&all, Path::new("/w/api"), script, &l).unwrap();
        assert_eq!((ws.id.as_str(), pane.pane_id.as_str()), ("/w/api", "w3:p2"));
        let beat = one("api", "./run_celery_beat.sh");
        assert!(super::bound_record(&all, Path::new("/w/api"), script, &beat).is_none());
    }

    #[test]
    fn a_command_sticks_to_a_pane_that_ran_its_script_wherever_it_went() {
        use std::path::Path;
        let moved = workspace(
            "/w/home",
            serde_json::json!([
                { "pane_id": "w1:p1", "command": "zsh" },
                { "pane_id": "w1:p4", "command": "sh /state/runs/p/x.sh" },
            ]),
        );
        let stopped = workspace(
            "/w/api",
            serde_json::json!([{
                "pane_id": "w3:p9",
                "last": { "command": "sh /state/runs/p/y.sh", "cwd": null, "env": [] },
            }]),
        );
        let all = [moved, stopped];
        let l = one("api", "./runlocal.sh");
        let at = |script: &str| {
            super::bound_record(&all, Path::new("/w/api"), Path::new(script), &l)
                .map(|(_, pane)| pane.pane_id.clone())
        };
        assert_eq!(at("/state/runs/p/x.sh").as_deref(), Some("w1:p4"));
        assert_eq!(at("/state/runs/p/y.sh").as_deref(), Some("w3:p9"));
        assert_eq!(at("/state/runs/p/z.sh"), None);
    }

    #[test]
    fn a_sandboxs_copy_of_a_command_is_not_the_projects() {
        assert!(sandboxed(b"HOME=/h\0GERDR_SANDBOX=fix\0PATH=/b\0"));
        assert!(!sandboxed(b"HOME=/h\0MY_GERDR_SANDBOX=x\0PATH=/b\0"));
        assert!(!sandboxed(b""));
    }

    #[test]
    fn a_command_runs_elsewhere_in_its_folder_after_a_programs_path() {
        let main = Path::new("/w/api");
        let procs = vec![
            (main.to_path_buf(), "/bin/bash ./runlocal.sh".to_owned()),
            (
                main.to_path_buf(),
                "/v/bin/python /v/bin/celery -A x worker".to_owned(),
            ),
            (PathBuf::from("/w/other"), "make up".to_owned()),
        ];
        assert!(runs_in(&procs, main, "./runlocal.sh"));
        assert!(runs_in(&procs, main, "celery -A x worker"));
        assert!(!runs_in(&procs, main, "make up"), "another folder");
        assert!(!runs_in(&procs, main, "lery -A x worker"), "part of a word");
        assert!(!runs_in(&procs, main, "celery -A x"), "the start of it");
    }

    use super::*;
    use crate::projects::fixtures::TempDir;

    #[test]
    fn a_consoles_script_is_named_by_its_command() {
        let run = BTreeMap::from([("api".to_owned(), vec!["# tick api".to_owned()])]);
        let script = script_path(&root().join("p"), &id_of("api", "tick api"));
        let line = format!("sh {}", script.display());
        assert_eq!(
            console_command("p", &run, &line).as_deref(),
            Some("tick api")
        );
        assert_eq!(console_command("q", &run, &line), None, "another project's");
        assert_eq!(console_command("p", &run, "sh ./x.sh"), None);
        assert_eq!(console_command("p", &run, "tick api"), None);
    }

    #[test]
    fn a_start_runs_the_start_commands_unless_asked_without() {
        let ask: Ask = serde_json::from_str(r#"{"start":{"only":null}}"#).unwrap();
        assert_eq!(
            ask,
            Ask::Start {
                only: None,
                hook: true
            }
        );
        let ask: Ask = serde_json::from_str(r#"{"start":{"only":"a","hook":false}}"#).unwrap();
        assert_eq!(
            ask,
            Ask::Start {
                only: Some("a".into()),
                hook: false
            }
        );
    }

    #[test]
    fn each_command_is_listed_once_and_one_behind_a_hash_is_not_started() {
        let run = BTreeMap::from([(
            "api".to_owned(),
            vec![
                "make up".into(),
                "# make seed".into(),
                " make up ".into(),
                "".into(),
            ],
        )]);
        let all = listed(&run);
        let words: Vec<_> = all.iter().map(|l| (l.command.as_str(), l.on)).collect();
        assert_eq!(words, [("make up", true), ("make seed", false)]);
        assert_ne!(all[0].id, all[1].id);
        assert_ne!(id_of("api", "x"), id_of("web", "x"));
    }

    #[test]
    fn the_script_keeps_the_exit_code_and_what_runs_is_seen() {
        let tmp = TempDir::new();
        let path = script_path(&tmp.0, "a");
        let run = |command: &str| {
            std::fs::write(&path, script(&tmp.0, "a", command)).unwrap();
            let mut cmd = std::process::Command::new("sh");
            cmd.arg(&path).stdout(std::process::Stdio::null());
            cmd.spawn().unwrap()
        };
        assert_eq!(now(&tmp.0, "a", clock::now_secs()), Now::Starting);
        assert_eq!(now(&tmp.0, "a", 0), Now::Ended(None));
        run("echo 'it''s' && exit 3").wait().unwrap();
        assert_eq!(now(&tmp.0, "a", 0), Now::Ended(Some(3)));
        let mut child = run("sleep 30");
        let deadline = Instant::now() + Duration::from_secs(5);
        while now(&tmp.0, "a", 0) != Now::Running && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(now(&tmp.0, "a", 0), Now::Running);
        for child in process::children(Pid(child.id())) {
            let _ = process::signal(child, process::Signal::Kill);
        }
        child.wait().unwrap();
        assert!(matches!(now(&tmp.0, "a", 0), Now::Ended(Some(_))));
        // Killed with its terminal: no code, and nothing said of it.
        std::fs::remove_file(tmp.0.join("a.exit")).unwrap();
        assert_eq!(now(&tmp.0, "a", 0), Now::Ended(None));
    }

    #[test]
    fn only_an_end_the_user_did_not_ask_for_is_told() {
        let run = |quiet| Run {
            repo: "api".into(),
            command: "make up".into(),
            pane: "p".into(),
            started: 0,
            quiet,
        };
        let said = end_said(&run(false), Now::Ended(Some(2)));
        assert_eq!(said.as_deref(), Some("make up ended with exit code 2"));
        assert!(end_said(&run(false), Now::Ended(Some(0))).is_some());
        for (quiet, now) in [
            (true, Now::Ended(Some(2))),
            (false, Now::Ended(Some(INTERRUPTED))),
            (false, Now::Ended(None)),
            (false, Now::Running),
        ] {
            assert_eq!(end_said(&run(quiet), now), None);
        }
    }
}
