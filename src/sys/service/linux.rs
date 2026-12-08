//! Services on Linux: the user's systemd.

use crate::sys::process::Pid;
use std::process::{Command, Stdio};

pub(crate) fn capped(program: &str, group: &str, memory_high: &str, what: &str) -> Command {
    let capped = Command::new("systemctl")
        .args(["--user", "set-property", "--runtime", group])
        .arg(memory_high)
        .stdin(Stdio::null())
        .output();
    match capped {
        Ok(out) if out.status.success() => in_slice(program, Some(group), what),
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stderr);
            tracing::warn!(
                "{what} starts without a memory cap: systemctl: {}",
                said.trim()
            );
            in_slice(program, None, what)
        }
        Err(err) => {
            tracing::warn!("{what} starts without a memory cap: systemctl: {err}");
            in_slice(program, None, what)
        }
    }
}

/// `program`, run through `systemd-run` in `slice` when there is one: a
/// scope keeps the process, so its pid, session and env stay as spawned.
fn in_slice(program: &str, slice: Option<&str>, what: &str) -> Command {
    let Some(slice) = slice else {
        return Command::new(program);
    };
    let mut cmd = Command::new("systemd-run");
    cmd.args(["--user", "--scope", "--quiet", "--collect"])
        .arg(format!("--slice={slice}"))
        .arg(format!("--description={what} started by gerdr"))
        .args(["--", program]);
    cmd
}

pub(crate) fn user_unit(verb: &str, unit: &str) -> Result<(), String> {
    Command::new("systemctl")
        .args(["--user", verb, unit])
        .output()
        .map_err(|err| format!("systemctl: {err}"))
        .and_then(|out| {
            out.status
                .success()
                .then_some(())
                // Toasts have no full stop; systemctl's lines do.
                .ok_or_else(|| {
                    let said = String::from_utf8_lossy(&out.stderr);
                    said.trim().trim_end_matches('.').to_owned()
                })
        })
}

pub(crate) fn in_unit(pid: Pid, unit: &str) -> bool {
    let cgroup = std::fs::read_to_string(format!("/proc/{}/cgroup", pid.0)).unwrap_or_default();
    cgroup.contains(&format!("/{unit}.service"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capped_program_runs_in_the_slice() {
        let args = |cmd: &Command| -> Vec<String> {
            let program = cmd.get_program().to_string_lossy().into_owned();
            std::iter::once(program)
                .chain(cmd.get_args().map(|a| a.to_string_lossy().into_owned()))
                .collect()
        };
        let capped = args(&in_slice("herdr", Some("x.slice"), "herdr server"));
        assert_eq!(capped[0], "systemd-run");
        assert!(capped.contains(&"--scope".to_owned()));
        assert!(capped.contains(&"--slice=x.slice".to_owned()));
        assert!(capped.contains(&"--description=herdr server started by gerdr".to_owned()));
        assert_eq!(capped[capped.len() - 2..], ["--", "herdr"]);
        assert_eq!(args(&in_slice("herdr", None, "herdr server")), ["herdr"]);
    }
}
