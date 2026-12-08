//! Processes on Linux and macOS alike: signals, process groups, sessions.

use super::{Pid, Signal};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus};

/// The number of `signal`.
pub(crate) fn number(signal: Signal) -> i32 {
    match signal {
        Signal::End => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
        Signal::Interrupt => libc::SIGINT,
        Signal::Pause => libc::SIGSTOP,
        Signal::Resume => libc::SIGCONT,
    }
}

/// gerdr's own process group.
pub(crate) fn own_group() -> i32 {
    // Safety: getpgrp takes nothing and can't fail.
    unsafe { libc::getpgrp() }
}

/// Send `signal` to every process of process group `group`. Groups 0 and 1
/// (the caller's and init's, as `kill` reads them) and bad ids (-1 from a
/// failed `getpgid`) are refused, and so is gerdr's own group. Whether it
/// was sent.
pub(crate) fn kill_group(group: i32, signal: i32) -> bool {
    if group <= 1 || group == own_group() {
        return false;
    }
    // Safety: kill takes no pointers; a group already gone is ESRCH.
    unsafe { libc::kill(-group, signal) == 0 }
}

/// Send `signal` to process `pid` alone. Pids that `kill` would read as a
/// group (0, and those past `i32::MAX`), init's and gerdr's own are refused.
/// Whether it was sent.
pub(crate) fn kill_pid(pid: u32, signal: i32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    if pid <= 1 || pid as u32 == std::process::id() {
        return false;
    }
    // Safety: kill takes no pointers; a pid already gone is ESRCH.
    unsafe { libc::kill(pid, signal) == 0 }
}

fn refused() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "not a process gerdr may signal",
    )
}

pub(crate) fn signal(pid: Pid, signal: Signal) -> std::io::Result<()> {
    let Ok(raw) = i32::try_from(pid.0) else {
        return Err(refused());
    };
    if raw <= 1 || pid.0 == std::process::id() {
        return Err(refused());
    }
    // Safety: kill takes no pointers; a pid already gone is ESRCH.
    match unsafe { libc::kill(raw, number(signal)) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

pub(crate) fn signal_group(group: Pid, signal: Signal) -> std::io::Result<()> {
    let Ok(raw) = i32::try_from(group.0) else {
        return Err(refused());
    };
    if raw <= 1 || raw == own_group() {
        return Err(refused());
    }
    // Safety: kill takes no pointers; a group already gone is ESRCH.
    match unsafe { libc::kill(-raw, number(signal)) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// `kill(target, 0)`: 0 when it may be signalled, else the error number.
fn probe(target: i32) -> Option<i32> {
    // Safety: signal 0 sends nothing, it only asks.
    match unsafe { libc::kill(target, 0) } {
        0 => None,
        _ => Some(std::io::Error::last_os_error().raw_os_error().unwrap_or(0)),
    }
}

pub(crate) fn exists(pid: Pid) -> bool {
    let Ok(raw) = i32::try_from(pid.0) else {
        return false;
    };
    matches!(probe(raw), None | Some(libc::EPERM))
}

pub(crate) fn can_signal(pid: Pid) -> bool {
    i32::try_from(pid.0).is_ok_and(|raw| probe(raw).is_none())
}

pub(crate) fn group_exists(group: Pid) -> bool {
    let Ok(raw) = i32::try_from(group.0) else {
        return false;
    };
    probe(-raw).is_none_or(|err| err != libc::ESRCH)
}

pub(crate) fn group_of_pid(pid: Pid) -> Option<Pid> {
    let raw = i32::try_from(pid.0).ok()?;
    // Safety: reads only; a pid gone gives -1.
    let group = unsafe { libc::getpgid(raw) };
    u32::try_from(group).ok().map(Pid)
}

pub(crate) fn new_group(cmd: &mut Command) -> &mut Command {
    cmd.process_group(0)
}

pub(crate) fn detach(cmd: &mut Command) -> &mut Command {
    // SAFETY: `setsid` is async-signal-safe, and nothing else runs in the hook.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    }
}

pub(crate) fn exit_signal(status: &ExitStatus) -> Option<i32> {
    status.signal()
}
