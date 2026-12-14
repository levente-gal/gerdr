//! Processes on Linux: what `/proc` says of them, and the parent-death
//! signal.

pub(crate) use super::unix::*;

use super::{Pid, Stat};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

pub(crate) fn start_time(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name, in parentheses, may hold spaces: the start time is
    // the 20th field after it.
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

pub(crate) fn stat(pid: Pid) -> Option<Stat> {
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", pid.0)).ok()?;
    stat_of(&stat)
}

/// The fields of the text of a `/proc/<pid>/stat`, whose second field (the
/// name, in parentheses) can hold anything.
fn stat_of(stat: &str) -> Option<Stat> {
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let parent = fields.next()?.parse().ok()?;
    let group = fields.next()?.parse().ok()?;
    // After the state, parent and group: starttime is the 20th after the name.
    let start = fields.nth(16)?.parse().ok()?;
    Some(Stat {
        state,
        parent: Pid(parent),
        group: Pid(group),
        start,
    })
}

pub(crate) fn list() -> Vec<Pid> {
    // A folder that can't be listed has no process to name.
    (std::fs::read_dir("/proc").into_iter().flatten().flatten())
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok().map(Pid))
        .collect()
}

pub(crate) fn children(pid: Pid) -> Vec<Pid> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{}/task", pid.0)) else {
        return Vec::new();
    };
    (tasks.flatten())
        .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
        .flat_map(|list| {
            (list.split_whitespace())
                .filter_map(|pid| pid.parse().ok().map(Pid))
                .collect::<Vec<_>>()
        })
        .collect()
}

pub(crate) fn cmdline(pid: Pid) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{}/cmdline", pid.0)).ok()
}

pub(crate) fn environ(pid: Pid) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{}/environ", pid.0)).ok()
}

pub(crate) fn cwd(pid: Pid) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{}/cwd", pid.0)).ok()
}

pub(crate) fn exe(pid: Pid) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{}/exe", pid.0)).ok()
}

pub(crate) fn name(pid: Pid) -> Option<String> {
    let comm = std::fs::read_to_string(format!("/proc/{}/comm", pid.0)).ok()?;
    Some(comm.trim_end_matches('\n').to_owned())
}

pub(crate) fn own_binary() -> std::io::Result<std::fs::Metadata> {
    std::fs::metadata("/proc/self/exe")
}

pub(crate) fn open_files(pid: Pid) -> Vec<PathBuf> {
    // Another user's: its open files can't be read.
    (std::fs::read_dir(format!("/proc/{}/fd", pid.0))
        .into_iter()
        .flatten()
        .flatten())
    .filter_map(|fd| std::fs::read_link(fd.path()).ok())
    .collect()
}

pub(crate) fn spawn_tied(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    // SAFETY: prctl only sets a flag of the child; it may run between fork
    // and exec.
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        })
    }
    .spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_line_reads_past_a_name_with_brackets() {
        let line = "42 (a) b (c) S 7 42 42 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 12345 0 0";
        let stat = stat_of(line).expect("read");
        assert_eq!(stat.state, 'S');
        assert_eq!(stat.parent, Pid(7));
        assert_eq!(stat.group, Pid(42));
        assert_eq!(stat.start, 12345);
    }
}
