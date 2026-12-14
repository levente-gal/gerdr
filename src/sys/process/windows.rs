//! Processes on Windows: `taskkill` ends them and `tasklist` finds them.
//! Windows has no signals, process groups or `/proc`, so pausing, the
//! process tree and what a process has open are unknown.

use super::{Pid, Signal, Stat};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn refused() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "not a process gerdr may signal",
    )
}

/// `taskkill` on `pid`; `tree` takes its children too, Windows' nearest to a
/// process group. Only ending and killing have a Windows match.
fn taskkill(pid: Pid, signal: Signal, tree: bool) -> std::io::Result<()> {
    if pid.0 == 0 || pid.0 == std::process::id() {
        return Err(refused());
    }
    let mut cmd = Command::new("taskkill");
    match signal {
        Signal::End => {}
        Signal::Kill => {
            cmd.arg("/F");
        }
        Signal::Interrupt | Signal::Pause | Signal::Resume => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                format!("Windows can't send SIG{}", signal.name()),
            ));
        }
    }
    if tree {
        cmd.arg("/T");
    }
    let out = cmd
        .args(["/PID", &pid.0.to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ))
    }
}

pub(crate) fn signal(pid: Pid, signal: Signal) -> std::io::Result<()> {
    taskkill(pid, signal, false)
}

pub(crate) fn signal_group(group: Pid, signal: Signal) -> std::io::Result<()> {
    taskkill(group, signal, true)
}

/// The image name of `pid` from `tasklist`, if it runs.
fn task(pid: Pid) -> Option<String> {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {}", pid.0), "/NH", "/FO", "CSV"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    task_name(&String::from_utf8_lossy(&out.stdout), pid)
}

/// The name in `tasklist /FO CSV` output whose PID column is `pid`.
fn task_name(csv: &str, pid: Pid) -> Option<String> {
    let want = format!("\"{}\"", pid.0);
    csv.lines().find_map(|line| {
        let mut fields = line.split(',');
        let name = fields.next()?;
        (fields.next()? == want).then(|| name.trim_matches('"').to_owned())
    })
}

pub(crate) fn exists(pid: Pid) -> bool {
    task(pid).is_some()
}

pub(crate) fn can_signal(pid: Pid) -> bool {
    exists(pid)
}

pub(crate) fn group_exists(group: Pid) -> bool {
    exists(group)
}

pub(crate) fn group_of_pid(_pid: Pid) -> Option<Pid> {
    None
}

pub(crate) fn new_group(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP)
}

pub(crate) fn detach(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS)
}

/// shortcut: a child outlives gerdr on Windows; put it in a job object that
/// kills on close when that matters.
pub(crate) fn die_with_parent(cmd: &mut Command) -> &mut Command {
    cmd
}

pub(crate) fn exit_signal(_status: &ExitStatus) -> Option<i32> {
    None
}

/// When `pid` was made, in hundredths of a second (`host::clock_ticks`)
/// since 1601, Windows' epoch; none once it has ended.
pub(crate) fn start_time(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: the handle is closed before return and used only in between;
    // each call writes only to the locals it is given.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut made, mut ended, mut kernel, mut user) = (zero, zero, zero, zero);
        let mut code = 0;
        let running = GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE as u32;
        let timed = GetProcessTimes(handle, &mut made, &mut ended, &mut kernel, &mut user) != 0;
        CloseHandle(handle);
        let made = (u64::from(made.dwHighDateTime) << 32) | u64::from(made.dwLowDateTime);
        // Made counts in 100 ns.
        (running && timed).then_some(made / 100_000)
    }
}

/// When `pid` started, by the wall clock.
pub(crate) fn started_at(pid: Pid) -> Option<std::time::SystemTime> {
    // Hundredths of a second from 1601 to 1970.
    const UNIX_EPOCH: u64 = 1_164_447_360_000;
    let since = start_time(pid.0)?.checked_sub(UNIX_EPOCH)?;
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_millis(since * 10))
}

pub(crate) fn stat(_pid: Pid) -> Option<Stat> {
    None
}

pub(crate) fn list() -> Vec<Pid> {
    Vec::new()
}

pub(crate) fn children(_pid: Pid) -> Vec<Pid> {
    Vec::new()
}

pub(crate) fn cmdline(_pid: Pid) -> Option<Vec<u8>> {
    None
}

pub(crate) fn environ(_pid: Pid) -> Option<Vec<u8>> {
    None
}

pub(crate) fn cwd(_pid: Pid) -> Option<PathBuf> {
    None
}

pub(crate) fn exe(pid: Pid) -> Option<PathBuf> {
    (pid.0 == std::process::id())
        .then(std::env::current_exe)
        .and_then(Result::ok)
}

pub(crate) fn name(pid: Pid) -> Option<String> {
    task(pid)
}

pub(crate) fn own_binary() -> std::io::Result<std::fs::Metadata> {
    std::fs::metadata(std::env::current_exe()?)
}

pub(crate) fn open_files(_pid: Pid) -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasklist_csv_gives_the_name_of_the_pid_asked() {
        let csv = "\"sh.exe\",\"412\",\"Console\",\"1\",\"5,120 K\"\r\n\
                   \"gerdr.exe\",\"41\",\"Console\",\"1\",\"9,000 K\"\r\n";
        assert_eq!(task_name(csv, Pid(41)).as_deref(), Some("gerdr.exe"));
        assert_eq!(task_name(csv, Pid(4)), None);
        assert_eq!(task_name("INFO: No tasks are running.", Pid(41)), None);
    }
}
