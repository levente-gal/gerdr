//! A project's start and stop commands: a shell line run before its session
//! starts, when it isn't running yet (`docker compose up -d`), and one run
//! after its session stops (`docker compose down`). Each runs with `sh -c`
//! in the project's folder, off the event loop, its output kept in a log
//! file under `~/.local/state/gerdr/hooks`; one that fails is told by the
//! last line it wrote.

use std::{
    fs::File,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(feature = "desktop")]
use calloop::channel;

use crate::{
    panes::herdr,
    projects::{Project, home, trust},
    sys::{
        dirs,
        process::{self, Pid, Signal},
        shell,
    },
};

/// How long the start commands may take: pulling images is slow.
pub const BEFORE_START_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// How long the stop commands may take.
pub const AFTER_STOP_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// How long a command told to end has before it is killed.
const END_WAIT: Duration = Duration::from_secs(5);
/// How often a running command is checked on.
const POLL: Duration = Duration::from_millis(100);

/// Which of a project's commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    BeforeStart,
    AfterStop,
}

impl Hook {
    /// What notices call it.
    pub fn label(self) -> &'static str {
        match self {
            Hook::BeforeStart => "start commands",
            Hook::AfterStop => "stop commands",
        }
    }

    /// Its log file's name part.
    fn slug(self) -> &'static str {
        match self {
            Hook::BeforeStart => "before-start",
            Hook::AfterStop => "after-stop",
        }
    }

    /// How long it may take.
    fn timeout(self) -> Duration {
        match self {
            Hook::BeforeStart => BEFORE_START_TIMEOUT,
            Hook::AfterStop => AFTER_STOP_TIMEOUT,
        }
    }

    /// Project `project`'s line for it; empty for none.
    pub fn line(self, project: &Project) -> &str {
        match self {
            Hook::BeforeStart => project.before_start.trim(),
            Hook::AfterStop => project.after_stop.trim(),
        }
    }
}

/// A project's start or stop commands that may run: the line, and the folder
/// it runs in.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Ready {
    line: String,
    dir: PathBuf,
}

/// Whether project `project`'s `hook` commands may run: none when it has
/// none, else why not, as the user is told. `unread`: what is said when its
/// settings file doesn't read (`run_commands::unreadable`), if it doesn't.
pub(crate) fn ready(
    project: &Project,
    hook: Hook,
    unread: Option<String>,
) -> Result<Option<Ready>, String> {
    let line = hook.line(project);
    if line.is_empty() {
        return Ok(None);
    }
    if let Some(why) = unread {
        return Err(why);
    }
    if !trust::trusted(project) {
        let name = &project.name;
        return Err(format!(
            "Didn't run {name}'s {}: they aren't trusted. Open {name} while it's stopped to see them",
            hook.label()
        ));
    }
    Ok(Some(Ready {
        line: line.to_owned(),
        dir: home::dir(project),
    }))
}

/// A finished run: the project's id, which commands, and why they failed.
#[cfg(feature = "desktop")]
pub type Done = (String, Hook, Result<(), String>);

/// The log file of project `id`'s `hook`.
pub fn log_file(id: &str, hook: Hook) -> PathBuf {
    dirs::state()
        .join("gerdr/hooks")
        .join(format!("{id}-{}.log", hook.slug()))
}

/// `sh -c line` in `dir`, its output to `log` (made anew), in a process
/// group of its own.
fn command(line: &str, dir: &Path, log: &Path) -> std::io::Result<Command> {
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let out = File::create(log)?;
    let mut cmd = shell::line(line);
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out);
    herdr::scrub_env(&mut cmd, None);
    Ok(cmd)
}

/// Run `line` with `sh -c` in `dir`, its output to `log`, killing it (and
/// what it started) after `timeout`; ended once `ended` says so. An error
/// says why it failed: the last line it wrote, else how it ended.
fn run(
    line: &str,
    dir: &Path,
    log: &Path,
    timeout: Duration,
    ended: impl Fn() -> bool,
) -> Result<(), String> {
    let mut cmd = command(line, dir, log).map_err(|err| err.to_string())?;
    let mut child = process::new_group(&mut cmd)
        .spawn()
        .map_err(|err| err.to_string())?;
    let mut deadline = Instant::now() + timeout;
    let mut told = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(_)) if told => return Err("it was stopped".into()),
            Ok(Some(status)) => break status,
            Ok(None) if !told && ended() => {
                told = true;
                deadline = Instant::now() + END_WAIT;
                // It leads its group.
                let _ = process::signal_group(Pid(child.id()), Signal::End);
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            Ok(None) => {
                let _ = process::signal_group(Pid(child.id()), Signal::Kill);
                // Only reaping: it was just killed.
                let _ = child.wait();
                return Err(match told {
                    true => "it was stopped".into(),
                    false => format!("timed out after {}s", timeout.as_secs()),
                });
            }
            Err(err) => return Err(err.to_string()),
        }
    };
    if status.success() {
        return Ok(());
    }
    let written = std::fs::read_to_string(log).unwrap_or_default();
    Err(crate::text::last_line(&written).map_or_else(|| status.to_string(), str::to_owned))
}

/// Run project `id`'s `hook`, which is `ready`, and wait for it; ended once
/// `ended` says so. What failed says where all it wrote is, not only its
/// last line.
pub(crate) fn run_of(
    id: &str,
    hook: Hook,
    ready: &Ready,
    ended: impl Fn() -> bool,
) -> Result<(), String> {
    let log = log_file(id, hook);
    run(&ready.line, &ready.dir, &log, hook.timeout(), ended).map_err(|err| {
        let home = crate::home_dir();
        let at = crate::sys::paths::display(&log, home.as_deref(), 60);
        tracing::warn!("project {id}'s {} failed: {err}", hook.label());
        format!("{err} \u{b7} all of it in {at}")
    })
}

/// Run project `id`'s `hook`, which is `ready`, on a thread of its own; `tx`
/// gets how it went.
#[cfg(feature = "desktop")]
pub(crate) fn spawn(id: String, hook: Hook, ready: Ready, tx: channel::Sender<Done>) {
    let spawned = std::thread::Builder::new()
        .name(format!("project {}", hook.slug()))
        .spawn(move || {
            let result = run_of(&id, hook, &ready, || false);
            let _ = tx.send((id, hook, result));
        });
    if let Err(err) = spawned {
        tracing::warn!("running the project's {}: {err}", hook.label());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::fixtures::{TempDir, project};

    const LONG: Duration = Duration::from_secs(10);

    #[test]
    fn runs_in_the_folder_and_logs_its_output() {
        let tmp = TempDir::new();
        let log = tmp.0.join("logs/run.log");
        run("echo hi && pwd > here", &tmp.0, &log, LONG, || false).unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "hi\n");
        let here = std::fs::read_to_string(tmp.0.join("here")).unwrap();
        assert_eq!(
            Path::new(here.trim()),
            crate::sys::fs::canonical(&tmp.0).unwrap()
        );
    }

    #[test]
    fn a_failure_says_its_last_line() {
        let tmp = TempDir::new();
        let log = tmp.0.join("run.log");
        let err = run(
            "echo pulling; echo 'no such service: db' >&2; exit 3",
            &tmp.0,
            &log,
            LONG,
            || false,
        );
        assert_eq!(err, Err("no such service: db".into()));
        let silent = run("exit 3", &tmp.0, &log, LONG, || false).unwrap_err();
        assert!(silent.contains('3'), "{silent}");
    }

    #[test]
    fn one_that_takes_too_long_is_killed() {
        let tmp = TempDir::new();
        let log = tmp.0.join("run.log");
        let started = Instant::now();
        let err = run("sleep 30", &tmp.0, &log, Duration::from_millis(300), || false).unwrap_err();
        assert!(err.starts_with("timed out"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn one_told_to_end_cleans_up_first() {
        let tmp = TempDir::new();
        let log = tmp.0.join("run.log");
        let started = Instant::now();
        let line = "trap 'echo bye > bye; exit 0' TERM; echo up > up; while :; do sleep 0.05; done";
        let up = tmp.0.join("up");
        let err = run(line, &tmp.0, &log, LONG, || up.exists()).unwrap_err();
        assert_eq!(err, "it was stopped");
        assert!(tmp.0.join("bye").exists());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn untrusted_or_unread_commands_dont_run_and_none_says_nothing() {
        let mut p = Project::new("hooks-gate-test".into(), "Shop".into());
        let unread = || Some("doesn't read".to_owned());
        assert_eq!(ready(&p, Hook::AfterStop, unread()), Ok(None));
        p.after_stop = "make down".into();
        assert_eq!(ready(&p, Hook::AfterStop, unread()), Err("doesn't read".into()));
        assert_eq!(ready(&p, Hook::BeforeStart, unread()), Ok(None));
        let why = ready(&p, Hook::AfterStop, None).unwrap_err();
        assert!(why.starts_with("Didn't run Shop's stop commands: they aren't trusted"), "{why}");
    }

    #[test]
    fn a_line_is_trimmed_and_empty_for_none() {
        let p = project(&[]);
        assert_eq!(Hook::BeforeStart.line(&p), "docker compose up -d");
        assert_eq!(Hook::AfterStop.line(&p), "");
    }
}
