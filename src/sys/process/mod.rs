//! Processes: gerdr's own children, told apart from one that took their pid
//! later, stopped by process group (never gerdr's own or init's), started
//! in a group or a session of their own; and what the system says of any
//! process (its parent, command line, folder, open files).
//!
//! The OS seam for processes (ADR 0017): no OS type in what it offers.
//! `unix.rs` holds what Linux and macOS share (signals, sessions, groups),
//! `linux.rs` what only Linux has (`/proc`, the parent-death signal).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant, SystemTime};

#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod imp;
#[cfg(unix)]
mod unix;

/// A process id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pid(pub u32);

/// What a signal asks of a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Signal {
    /// End, cleaning up (TERM).
    End,
    /// End at once, no say in it (KILL).
    Kill,
    /// What Ctrl+C sends (INT).
    Interrupt,
    /// Stop where it is (STOP).
    Pause,
    /// Go on after `Pause` (CONT).
    Resume,
}

impl Signal {
    /// Its name as `kill -s` takes it: "TERM", "KILL"…
    pub fn name(self) -> &'static str {
        match self {
            Self::End => "TERM",
            Self::Kill => "KILL",
            Self::Interrupt => "INT",
            Self::Pause => "STOP",
            Self::Resume => "CONT",
        }
    }
}

/// What the system says of a running process at one look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    /// Its state letter: `R`, `S`, `Z` for a zombie…
    pub state: char,
    pub parent: Pid,
    /// The process group it is in, by its leader.
    pub group: Pid,
    /// When it started, in clock ticks after boot (see `start_time`).
    pub start: u64,
}

impl Stat {
    /// Ended, and only waiting to be reaped.
    pub fn zombie(&self) -> bool {
        self.state == 'Z'
    }
}

/// A process gerdr started, told apart from one that took its pid later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    pub pid: u32,
    /// When it started, in clock ticks after boot (see `start_time`).
    pub start: u64,
}

impl Process {
    /// `pid`, started a moment ago.
    pub fn new(pid: u32) -> Self {
        Self {
            pid,
            start: start_time(pid).unwrap_or_default(),
        }
    }

    /// Whether it still runs.
    pub fn runs(&self) -> bool {
        start_time(self.pid) == Some(self.start)
    }
}

/// When `pid` started, in clock ticks after boot; none when it doesn't run.
pub fn start_time(pid: u32) -> Option<u64> {
    imp::start_time(pid)
}

/// Send `signal` to every process of process group `group`. Groups 0 and 1
/// (the caller's and init's, as `kill` reads them) and bad ids (-1 from a
/// failed `getpgid`) are refused, and so is gerdr's own group. Whether it
/// was sent.
///
/// Old form: callers move to `signal_group` in wave 1 of the OS seams.
pub fn kill_group(group: i32, signal: i32) -> bool {
    imp::kill_group(group, signal)
}

/// Send `signal` to process `pid` alone. Pids that `kill` would read as a
/// group (0, and those past `i32::MAX`), init's and gerdr's own are refused.
/// Whether it was sent.
///
/// Old form: callers move to `signal` in wave 1 of the OS seams.
pub fn kill_pid(pid: u32, signal: i32) -> bool {
    imp::kill_pid(pid, signal)
}

/// The process group `child` leads, started with `process_group(0)`.
pub fn group_of(child: &Child) -> i32 {
    i32::try_from(child.id()).unwrap_or(0)
}

/// Stop the process group `child` leads: SIGTERM, then SIGKILL once it
/// ended or after `wait`, so helpers it left go too. Reaps `child`.
pub fn stop_group(child: &mut Child, wait: Duration) {
    let group = group_of(child);
    imp::kill_group(group, imp::number(Signal::End));
    let start = Instant::now();
    while start.elapsed() < wait {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    imp::kill_group(group, imp::number(Signal::Kill));
    // Only reaping: it is gone either way.
    let _ = child.wait();
}

/// What `cmd` printed, run in a process group of its own, which is stopped
/// after `limit`.
pub(crate) fn output_within(
    mut cmd: std::process::Command,
    limit: Duration,
) -> Result<std::process::Output, String> {
    new_group(&mut cmd);
    let mut child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|err| {
            let program = cmd.get_program().to_string_lossy();
            match err.kind() {
                std::io::ErrorKind::NotFound => format!("{program} is not installed"),
                _ => format!("{program}: {err}"),
            }
        })?;
    fn drain(
        pipe: Option<impl std::io::Read + Send + 'static>,
    ) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            buf
        })
    }
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(100)),
            Ok(None) => {
                stop_group(&mut child, Duration::from_secs(5));
                return Err(format!("no answer in {}s", limit.as_secs()));
            }
            Err(err) => return Err(err.to_string()),
        }
    };
    Ok(std::process::Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// Send `signal` to process `pid` alone. Pids that would name a group (0,
/// those past `i32::MAX`), init's and gerdr's own are refused.
pub fn signal(pid: Pid, signal: Signal) -> std::io::Result<()> {
    imp::signal(pid, signal)
}

/// Send `signal` to every process of the group `group` leads. Groups 0 and
/// 1 and gerdr's own are refused.
pub fn signal_group(group: Pid, signal: Signal) -> std::io::Result<()> {
    imp::signal_group(group, signal)
}

/// Whether process `pid` exists, another user's too.
pub fn exists(pid: Pid) -> bool {
    imp::exists(pid)
}

/// Whether gerdr may signal process `pid`: it exists and is the user's.
pub fn can_signal(pid: Pid) -> bool {
    imp::can_signal(pid)
}

/// Whether process group `group` still has processes. A group the user
/// can't signal counts as there.
pub fn group_exists(group: Pid) -> bool {
    imp::group_exists(group)
}

/// The process group `pid` is in; none when it is gone.
pub fn group_of_pid(pid: Pid) -> Option<Pid> {
    imp::group_of_pid(pid)
}

/// Start `cmd` as the leader of a process group of its own, so the group
/// can be signalled whole (see `signal_group`).
pub fn new_group(cmd: &mut Command) -> &mut Command {
    imp::new_group(cmd)
}

/// Start `cmd` in a session of its own: no terminal's signal reaches it,
/// and it outlives gerdr. Not with `new_group`: a session leader leads its
/// group already, and the start fails.
pub fn detach(cmd: &mut Command) -> &mut Command {
    imp::detach(cmd)
}

/// Have `cmd` end (TERM) when the thread that started it ends, gerdr
/// crashing or not. Where the system can't, it is left as it is.
pub fn die_with_parent(cmd: &mut Command) -> &mut Command {
    imp::die_with_parent(cmd)
}

/// Start `command` in a session of its own (see `detach`), its output to
/// `log`; a thread reaps it when it ends. Its pid.
pub fn spawn_detached(command: &mut Command, log: Option<File>) -> Result<Pid, String> {
    let (out, err) = match log {
        Some(file) => {
            let copy = file.try_clone().map_err(|e| e.to_string())?;
            (Stdio::from(file), Stdio::from(copy))
        }
        None => (Stdio::null(), Stdio::null()),
    };
    command.stdin(Stdio::null()).stdout(out).stderr(err);
    detach(command);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let pid = Pid(child.id());
    std::thread::spawn(move || {
        // Only reaps it: nobody waits for how it ended.
        let _ = child.wait();
    });
    Ok(pid)
}

/// The signal that ended a process, if one did.
pub fn exit_signal(status: &ExitStatus) -> Option<i32> {
    imp::exit_signal(status)
}

/// What the system says of process `pid` now; none when it is gone.
pub fn stat(pid: Pid) -> Option<Stat> {
    imp::stat(pid)
}

/// Every process now.
pub fn list() -> Vec<Pid> {
    imp::list()
}

/// The processes `pid` started that still run.
pub fn children(pid: Pid) -> Vec<Pid> {
    imp::children(pid)
}

/// Process `pid`'s command line, as it has it now: each argument ended by
/// a NUL byte. A program may write over its own (a browser's title).
pub fn cmdline(pid: Pid) -> Option<Vec<u8>> {
    imp::cmdline(pid)
}

/// Process `pid`'s arguments, the empty ones left out (see `cmdline`).
pub fn args(pid: Pid) -> Option<Vec<OsString>> {
    Some(split_nul(&cmdline(pid)?))
}

/// Process `pid`'s environment as it started with it: each `KEY=value`
/// ended by a NUL byte. None for another user's.
pub fn environ(pid: Pid) -> Option<Vec<u8>> {
    imp::environ(pid)
}

/// Process `pid`'s environment, by key (see `environ`).
pub fn env(pid: Pid) -> Option<Vec<(OsString, OsString)>> {
    let pairs = split_nul(&environ(pid)?);
    Some(
        pairs
            .into_iter()
            .filter_map(|pair| {
                let bytes = pair.as_encoded_bytes();
                let eq = bytes.iter().position(|&b| b == b'=')?;
                // SAFETY: both halves come from one OsString, split at an
                // ASCII byte.
                let (key, value) = unsafe {
                    (
                        std::ffi::OsStr::from_encoded_bytes_unchecked(&bytes[..eq]),
                        std::ffi::OsStr::from_encoded_bytes_unchecked(&bytes[eq + 1..]),
                    )
                };
                Some((key.to_owned(), value.to_owned()))
            })
            .collect(),
    )
}

/// The folder process `pid` runs in.
pub fn cwd(pid: Pid) -> Option<PathBuf> {
    imp::cwd(pid)
}

/// The program process `pid` runs.
pub fn exe(pid: Pid) -> Option<PathBuf> {
    imp::exe(pid)
}

/// Process `pid`'s short name, as the system keeps it (cut to 15 bytes on
/// Linux).
pub fn name(pid: Pid) -> Option<String> {
    imp::name(pid)
}

/// The binary this process runs, as it was started: still that one once
/// another is written over it on disk.
pub fn own_binary() -> std::io::Result<std::fs::Metadata> {
    imp::own_binary()
}

/// The files, sockets and pipes process `pid` holds open, by what they
/// link to; none for another user's.
pub fn open_files(pid: Pid) -> Vec<PathBuf> {
    imp::open_files(pid)
}

/// Whether process `pid` holds file `path` open, by the name it has with
/// no symlinks on the way.
pub fn holds_open(pid: Pid, path: &Path) -> bool {
    open_files(pid).iter().any(|open| open == path)
}

/// When process `pid` started, by the wall clock.
pub fn started_at(pid: Pid) -> Option<SystemTime> {
    let ticks = start_time(pid.0)?;
    let booted = crate::sys::host::boot_time()?;
    let per_second = crate::sys::host::clock_ticks();
    let since_boot = Duration::from_millis(ticks * 1000 / per_second.max(1));
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(booted) + since_boot)
}

/// `bytes`, split at NUL bytes, the empty parts left out.
fn split_nul(bytes: &[u8]) -> Vec<OsString> {
    bytes
        .split(|&b| b == 0)
        .filter(|field| !field.is_empty())
        // SAFETY: bytes the system gave as an OS string, split at NUL.
        .map(|field| unsafe { std::ffi::OsStr::from_encoded_bytes_unchecked(field) }.to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_process_has_a_start_time() {
        let me = std::process::id();
        assert!(start_time(me).is_some());
        assert_eq!(start_time(me), start_time(me));
        assert_eq!(start_time(u32::MAX), None);
    }

    #[test]
    fn a_process_runs_until_reaped() {
        let me = Process::new(std::process::id());
        assert!(me.runs());
        let moved = Process {
            start: me.start + 1,
            ..me
        };
        assert!(!moved.runs());
    }

    #[test]
    fn stop_group_ends_its_group() {
        // Its own group only: nothing outside it is signalled.
        let mut child = new_group(Command::new("sh").args(["-c", "sleep 30 & sleep 30"]))
            .spawn()
            .expect("sh runs");
        let at = Instant::now();
        stop_group(&mut child, Duration::from_secs(5));
        assert!(at.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn kill_group_refuses_init_and_its_own() {
        // Signal 0 sends nothing, even when it is let through.
        assert!(!kill_group(0, 0));
        assert!(!kill_group(1, 0));
        assert!(!kill_group(-1, 0));
        assert!(!kill_group(imp::own_group(), 0));
    }

    #[test]
    fn kill_pid_refuses_groups_init_and_itself() {
        assert!(!kill_pid(0, 0));
        assert!(!kill_pid(1, 0));
        assert!(!kill_pid(u32::MAX, 0));
        assert!(!kill_pid(std::process::id(), 0));
        let mut child = new_group(Command::new("sleep").arg("30"))
            .spawn()
            .expect("sleep runs");
        assert!(kill_pid(child.id(), imp::number(Signal::Kill)));
        let _ = child.wait();
    }

    #[test]
    fn signal_refuses_groups_init_and_itself() {
        // Pause is never sent: each of these is refused first.
        assert!(signal(Pid(0), Signal::Pause).is_err());
        assert!(signal(Pid(1), Signal::Pause).is_err());
        assert!(signal(Pid(u32::MAX), Signal::Pause).is_err());
        assert!(signal(Pid(std::process::id()), Signal::Pause).is_err());
        assert!(signal_group(Pid(0), Signal::Pause).is_err());
        assert!(signal_group(Pid(1), Signal::Pause).is_err());
    }

    #[test]
    fn a_child_of_its_own_is_seen_and_ended() {
        // Its own group only: nothing outside it is signalled.
        let mut child = new_group(Command::new("sleep").arg("30"))
            .spawn()
            .expect("sleep runs");
        let pid = Pid(child.id());
        assert!(exists(pid) && can_signal(pid));
        assert_eq!(group_of_pid(pid), Some(pid));
        let stat = stat(pid).expect("its stat");
        assert_eq!(stat.parent, Pid(std::process::id()));
        assert_eq!(stat.group, pid);
        assert!(children(Pid(std::process::id())).contains(&pid));
        assert!(list().contains(&pid));
        assert_eq!(name(pid).as_deref(), Some("sleep"));
        assert_eq!(args(pid), Some(vec!["sleep".into(), "30".into()]));
        assert!(env(pid).is_some_and(|env| !env.is_empty()));
        assert_eq!(cwd(pid), std::env::current_dir().ok());
        assert!(started_at(pid).is_some());
        signal_group(pid, Signal::Kill).expect("its group ends");
        let status = child.wait().expect("reaped");
        assert_eq!(exit_signal(&status), Some(9));
        assert!(!exists(pid));
    }
}
