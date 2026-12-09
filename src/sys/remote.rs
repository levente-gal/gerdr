//! Commands on another machine over ssh: a master connection each link
//! keeps, and the commands that go over it.
//!
//! The OS seam for other machines (ADR 0017). The other machine is taken
//! for a Linux one with a POSIX shell: the scripts here read its `/proc`.
//! Windows' OpenSSH has no master connections; a port there would need
//! another way.

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use crate::sys::shell::quote;
use std::path::Path;
use std::process::{Command, Stdio};

/// The master connection to `target`, its socket at `control`, giving up
/// after `secs` to connect: ssh in batch mode (no prompts), its errors on
/// a pipe. It ends with the thread that starts it, gerdr crashing or not:
/// an `ssh` left behind would hold a connection nothing uses.
pub fn master_command(target: &str, control: &Path, secs: u32) -> Command {
    let mut ssh = Command::new("ssh");
    ssh.args(["-N", "-M", "-S"])
        .arg(control)
        .args([
            "-o",
            "BatchMode=yes",
            "-o",
            "ControlPersist=no",
            "-o",
            "StreamLocalBindUnlink=yes",
            "-o",
            "ServerAliveInterval=3",
            "-o",
            "ServerAliveCountMax=3",
            "-o",
        ])
        .arg(format!("ConnectTimeout={secs}"))
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::sys::process::die_with_parent(&mut ssh);
    ssh
}

/// `ssh` to `target` over the master at `control`.
pub fn over_master(control: &Path, target: &str) -> Command {
    let mut ssh = Command::new("ssh");
    ssh.arg("-S")
        .arg(control)
        .args(["-o", "BatchMode=yes", "-o", "ControlMaster=no"])
        .arg(target);
    ssh
}

/// The script looking around a machine, for `sh` there: it prints what
/// `machines::parse_site` reads, and leaves the machine an id (`new_id`)
/// if it has none. `agent_env` names, space-separated, the variables of
/// the login shell's to say too. Noise from a login shell's startup files
/// doesn't matter: only the lines of `env` asked for are kept.
pub fn look_script(new_id: &str, leave: &str, agent_env: &str) -> String {
    format!(
        r#"e=$("${{SHELL:-/bin/sh}}" -lc env </dev/null 2>/dev/null)
pick() {{ printf '%s\n' "$e" | sed -n "s/^$1=//p" | tail -n 1; }}
p=$(pick PATH); d=$(pick XDG_DATA_HOME); c=$(pick XDG_CONFIG_HOME)
d=${{d:-$HOME/.local/share}}; c=${{c:-$HOME/.config}}
echo "HOME=$HOME"; echo "DATA=$d"; echo "CONFIG=$c"
for n in {agent_env}; do echo "ENV_$n=$(pick "$n")"; done
h=$(PATH="$p:$HOME/.local/bin:$HOME/.cargo/bin:$PATH"; export PATH; command -v herdr)
echo "HERDR=$h"
echo "GERDR=$(PATH="$p:$HOME/.local/bin:$HOME/.cargo/bin:$PATH"; export PATH; command -v gerdr)"
r=$(pick XDG_RUNTIME_DIR); echo "RUNTIME=${{r:-${{XDG_RUNTIME_DIR:-/run/user/$(id -u)}}}}"
if [ -n "$h" ]; then echo "VERSION=$("$h" --version 2>/dev/null)"; fi
f="$d/gerdr/machine-id"
mkdir -p "$d/gerdr" && {{ [ -s "$f" ] || echo {new_id} > "$f"; }}
{leave}echo "MACHINE=$(cat "$f" 2>/dev/null)"
echo "NOW=$(date +%s)"
"#
    )
}

/// `kill`, run only when `pid` passes the rule of `verify`'s `still_check`
/// there: pid file `file` names it and was written since that machine
/// booted, and a process of its group alive has `marker` (`verify::marker_of`)
/// in its environment, or is the leader running `script` (a name in its
/// command line). Zombies are passed over.
pub fn guarded_script(file: &str, pid: i32, script: &str, marker: &str, kill: &str) -> String {
    format!(
        r#"f={file}
b=$(sed -n 's/^btime //p' /proc/stat)
[ -n "$b" ] && [ -e "$f" ] || exit 0
[ "$(head -n 1 "$f" | tr -d ' ')" = {pid} ] || exit 0
[ "$(stat -c %Y "$f")" -ge "$b" ] || exit 0
n=0
for s in /proc/[0-9]*/stat; do
  r=$(sed 's/.*) //' "$s" 2>/dev/null) || continue
  set -- $r
  [ "${{3:-}}" = {pid} ] || continue
  [ "$1" = Z ] && continue
  p=${{s#/proc/}}
  p=${{p%/stat}}
  if tr '\0' '\n' 2>/dev/null <"/proc/$p/environ" | grep -qxF -- {marker}; then
    n=$((n + 1))
  elif [ "$p" = {pid} ] && tr '\0' ' ' 2>/dev/null <"/proc/$p/cmdline" | grep -qF -- {script}; then
    n=$((n + 1))
  fi
done
[ "$n" -gt 0 ] || exit 0
{kill}"#,
        file = quote(file),
        script = quote(script),
        marker = quote(marker),
    )
}
