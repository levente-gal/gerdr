//! A project's run commands (`workflow.run`), run from its repositories'
//! main worktrees by the flow daemon, for a browser (ADR 0025). Each runs in
//! a pane of its own, in a herdr workspace called "Run" of the project's
//! session, through a small script that keeps its process id and its exit
//! code: what runs is read from those, with no herdr to ask.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    Project, RunState, WorkspaceRecord, hooks,
    hooks::Hook,
    keeper::{Kept, Save},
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

/// The herdr workspace holding the consoles, by its label: a window shows
/// it and keeps no record of it.
pub const WORKSPACE: &str = "Run";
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
    /// How they stand.
    Standing,
    /// How command `only` stands, with the end of its console's output.
    Console {
        only: String,
    },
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
    /// Stop the project's whole session, its agents too.
    StopProject,
    /// A window closes the console of herdr pane `pane`: what ran in it
    /// stopped on purpose, so its end is not told.
    Closing {
        pane: String,
    },
}

fn yes() -> bool {
    true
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
    /// The herdr workspace of the consoles.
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
}

impl Runs {
    /// Whether any runs, or is being started or stopped.
    pub fn busy(&self) -> bool {
        !self.doing.is_empty() || self.told.values().flatten().any(|now| now.up())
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

/// Each process's folder and its arguments joined by spaces.
fn processes() -> Vec<(PathBuf, String)> {
    (process::list().into_iter())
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

impl Daemon {
    /// Do `ask` of project `project`'s run commands, or say why not.
    pub(crate) fn run_commands(&mut self, project: &str, ask: Ask) -> Reply {
        let done = match ask {
            Ask::Standing => self.runs_standing(project),
            Ask::Console { only } => self.runs_console(project, &only),
            Ask::Closing { pane } => {
                self.runs_closing(project, &pane);
                Ok(Value::Null)
            }
            ask => self.runs_ask(project, ask).map(|()| Value::Null),
        };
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

    fn runs_standing(&mut self, project: &str) -> Result<Value, String> {
        let commands: Vec<Value> = (self.runs_all(project)?.into_iter())
            .map(|(l, run)| {
                let (state, code) = match run.as_ref().map(|(_, now)| *now) {
                    _ if l.elsewhere => ("elsewhere", None),
                    None => ("idle", None),
                    Some(Now::Starting) => ("starting", None),
                    Some(Now::Running) => ("running", None),
                    Some(Now::Ended(None | Some(INTERRUPTED))) => ("stopped", None),
                    Some(Now::Ended(code)) => ("ended", code),
                };
                json!({
                    "id": l.id,
                    "repo": l.repo,
                    "command": l.command,
                    "on": l.on,
                    "state": state,
                    "code": code,
                    "pane": run.map(|(run, _)| run.pane),
                })
            })
            .collect();
        let workspace = self.book(project).workspace.clone();
        let runs = self.runs();
        Ok(json!({
            "commands": commands,
            "workspace": workspace,
            "doing": runs.doing.get(project),
            "failed": runs.failed.get(project),
        }))
    }

    /// Command `only` of project `project` as `runs_standing` tells it,
    /// with the end of its console's output as `text`, or why there is
    /// none as `gone`, and what the project's commands are doing.
    fn runs_console(&mut self, project: &str, only: &str) -> Result<Value, String> {
        let standing = self.runs_standing(project)?;
        let all = standing["commands"].as_array();
        let mut page = (all.and_then(|all| all.iter().find(|c| c["id"] == only).cloned()))
            .ok_or("No such command")?;
        let session = self.runs_held(project)?.session;
        let read = match (standing["workspace"].as_str(), page["pane"].as_str()) {
            _ if page["state"] == "elsewhere" => {
                Err("gerdr didn't start it: its output is in the terminal it runs in".to_owned())
            }
            (Some(workspace), Some(pane)) => console(&session, workspace, pane, CONSOLE_LINES),
            _ => Err("It wasn't started yet".to_owned()),
        };
        match read {
            Ok(text) => page["text"] = json!(text),
            // herdr not running, most often: the project is stopped.
            Err(why) if herdr::is_running(&session) => page["gone"] = json!(why),
            Err(_) => page["gone"] = json!("The project is stopped"),
        }
        page["doing"] = standing["doing"].clone();
        page["failed"] = standing["failed"].clone();
        Ok(page)
    }

    fn runs_ask(&mut self, project: &str, ask: Ask) -> Result<(), String> {
        let stopping = matches!(ask, Ask::Stop { .. } | Ask::StopProject);
        let all = self.runs_of(project, stopping)?;
        if let Some(doing) = self.runs().doing.get(project) {
            return Err(format!("Wait until this is done: {doing}"));
        }
        let only = match &ask {
            Ask::Start { only, .. } | Ask::Stop { only } => only.as_ref(),
            Ask::Restart { only } => Some(only),
            Ask::Standing | Ask::Console { .. } | Ask::StopProject | Ask::Closing { .. } => None,
        };
        if let Some(id) = only
            && !all.iter().any(|(l, _)| l.id == *id)
        {
            return Err("That command is gone: look again".into());
        }
        let daemon = (self.homes().daemon.upgrade()).ok_or("The flow daemon isn't up yet")?;
        let worker = Worker {
            daemon,
            project: project.to_owned(),
        };
        let doing = match &ask {
            Ask::Start { .. } => "Starting…",
            Ask::Restart { .. } => "Restarting…",
            Ask::StopProject => "Stopping the project…",
            Ask::Stop { .. } | Ask::Standing | Ask::Console { .. } | Ask::Closing { .. } => {
                "Stopping…"
            }
        };
        std::thread::Builder::new()
            .name("run commands".into())
            .spawn(move || {
                let end = match ask {
                    Ask::Start { only, hook } => worker.start(only.as_deref(), hook),
                    Ask::Stop { only } => worker.stop(only.as_deref()),
                    Ask::Restart { only } => worker.restart(&only),
                    Ask::StopProject => worker.stop_project(),
                    Ask::Standing | Ask::Console { .. } | Ask::Closing { .. } => Ok(()),
                };
                worker.with(|daemon| {
                    let project = &worker.project;
                    daemon.runs().doing.remove(project);
                    if let Err(why) = end {
                        tracing::warn!("running {project}: {why}");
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

    /// The console of herdr pane `pane` closes: what ran in it ends quiet.
    fn runs_closing(&mut self, project: &str, pane: &str) {
        let closing =
            (self.book(project).runs.iter()).any(|(_, run)| run.pane == pane && !run.quiet);
        if closing {
            self.book_change(project, |book| {
                for run in book.runs.values_mut().filter(|run| run.pane == pane) {
                    run.quiet = true;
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
            if self.runs().told.get(&project) != Some(&states) {
                self.runs().told.insert(project.clone(), states);
                self.runs_tell(&project);
            }
        }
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
        if wanted.is_empty() {
            return Ok(());
        }
        // The commands a yes trusted, not ones changed since it.
        if !super::trust::trusted(&project) {
            return Err(format!("{}'s commands changed: look again", project.name));
        }
        let line = Hook::BeforeStart.line(&project);
        if hook && first && !line.is_empty() {
            hooks::run_of(
                &project.id,
                Hook::BeforeStart,
                line,
                &super::home::dir(&project),
            )
            .map_err(|why| format!("The start commands failed: {why}"))?;
        }
        let repos = crate::features::project_root(&project)?;
        let mut problems = Vec::new();
        let mut preps = Vec::new();
        let mut consoles = Consoles::open(&project.session, &display)?;
        for l in wanted {
            let repo = (repos.repos.iter().chain(&repos.home)).find(|r| r.name == l.repo);
            let Some(main) = repo.map(|r| r.main.as_path()) else {
                problems.push(format!("No repository {} here: {}", l.repo, l.command));
                continue;
            };
            match self.ready(&mut consoles, l, main, &tab_name(l, several)) {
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

    /// A pane for command `l` in `main`, and its script: noted as started.
    fn ready(
        &self,
        consoles: &mut Consoles,
        l: &Listed,
        main: &Path,
        tab: &str,
    ) -> Result<String, String> {
        let (workspace, was) = self.with(|d| {
            let book = d.book(&self.project);
            let was = book.runs.get(&l.id).map(|run| run.pane.clone());
            (book.workspace.clone(), was)
        });
        let dir = self.dir();
        std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
        for ext in ["pid", "exit"] {
            let _ = std::fs::remove_file(dir.join(format!("{}.{ext}", l.id)));
        }
        let script = script(&dir, &l.id, &l.command);
        std::fs::write(script_path(&dir, &l.id), script).map_err(|err| err.to_string())?;
        let (workspace, pane) = consoles.pane(workspace.as_deref(), was.as_deref(), main, tab)?;
        self.with(|d| {
            d.book_change(&self.project, |book| {
                book.workspace = Some(workspace);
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

    fn restart(&self, only: &str) -> Result<(), String> {
        self.stop(Some(only))?;
        if !self.stopped(Some(only), STOP_WAIT) {
            return Err("It didn't stop, so it wasn't started again".into());
        }
        self.start(Some(only), false)
    }

    /// Stop the project's session: its commands first, as they may have
    /// something to put away.
    fn stop_project(&self) -> Result<(), String> {
        if let Err(why) = self.stop(None) {
            tracing::warn!("stopping {}: {why}", self.project);
        }
        self.stopped(None, PROJECT_STOP_WAIT);
        let held = self.with(|d| d.runs_held(&self.project))?;
        herdr::stop_server(&held.session)
            .map_err(|why| format!("Couldn't stop the project: {why}"))?;
        // A window starting on its own isn't to open it.
        if let Err(why) = self.keep_stopped() {
            tracing::warn!("keeping that {} was stopped: {why}", self.project);
        }
        let project = (self.with(|d| d.runs_project(&self.project)))
            .map_err(|why| format!("Stopped {}. {why}", held.name))?;
        let line = Hook::AfterStop.line(&project);
        if line.is_empty() {
            return Ok(());
        }
        if !super::trust::trusted(&project) {
            let name = &project.name;
            return Err(format!(
                "Didn't run {name}'s stop commands: they aren't trusted. Open {name} while it's stopped to see them"
            ));
        }
        let home = super::home::dir(&project);
        hooks::run_of(&project.id, Hook::AfterStop, line, &home)
            .map_err(|why| format!("The stop commands failed: {why}"))
    }

    fn keep_stopped(&self) -> Result<(), String> {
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

/// The consoles' workspace in a project's session.
struct Consoles {
    herdr: Herdr,
    env: Value,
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
        Ok(Self { herdr, env })
    }

    /// The workspace and pane a command runs in: `was`, its last one, if
    /// its shell waits there, else a new tab.
    fn pane(
        &mut self,
        workspace: Option<&str>,
        was: Option<&str>,
        cwd: &Path,
        tab: &str,
    ) -> Result<(String, String), String> {
        // herdr may have given the ids to another workspace since.
        let there = workspace.filter(|id| is_consoles(&mut self.herdr, id));
        let Some(workspace) = there else {
            // With no metadata of gerdr's: its folder is no workspace's.
            let params = json!({ "cwd": cwd, "label": WORKSPACE, "env": self.env });
            let made = self.herdr.call("workspace.create", params)?;
            let pane: herdr::PaneInfo = serde_json::from_value(made["root_pane"].clone())
                .map_err(|err| format!("workspace.create: {err}"))?;
            if let Err(why) = self.herdr.tab_rename(&pane.tab_id, tab) {
                tracing::warn!("naming a console's tab: {why}");
            }
            return Ok((pane.workspace_id, pane.pane_id));
        };
        if let Some(was) = was
            && (self.herdr.pane_list(workspace)?.iter()).any(|p| p.pane_id == was)
            && prepare::step(&self.herdr.process_info(was)) == Step::Send
        {
            return Ok((workspace.to_owned(), was.to_owned()));
        }
        let pane = (self.herdr).tab_create(workspace, cwd, Some(tab), &self.env)?;
        Ok((workspace.to_owned(), pane.pane_id))
    }
}

/// Whether herdr workspace `id` is the consoles'.
fn is_consoles(herdr: &mut Herdr, id: &str) -> bool {
    herdr
        .workspace_get(id)
        .is_ok_and(|ws| ws.label == WORKSPACE)
}

/// The last lines of console `pane`, with their colours: only of a pane in
/// the consoles' workspace `workspace`, as a page may read no other.
fn console(session: &str, workspace: &str, pane: &str, lines: usize) -> Result<String, String> {
    let mut herdr = Herdr::on_socket(herdr::socket_path(session));
    let mine = is_consoles(&mut herdr, workspace)
        && (herdr.pane_info(pane)).is_ok_and(|p| p.workspace_id == workspace);
    if !mine {
        return Err("Its console is gone".into());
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
