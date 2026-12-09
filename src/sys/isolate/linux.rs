//! Isolation on Linux: user and network namespaces (`unshare`), pasta to
//! lead ports, `nsenter` to run inside.

use super::Isolation;
use crate::sys::process::{self, Pid, Signal};
use crate::sys::shell::quote;
use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

pub(crate) const ISOLATION: Isolation = Isolation::Full;
pub(crate) const TOOLS: &[&str] = &["pasta", "unshare", "nsenter"];
pub(crate) const PROXY: &str = "pasta";
pub(crate) const ENTER: &str = "nsenter";

/// The network process `pid` is in, by what its namespace link reads.
fn network_of(pid: &str) -> Option<std::path::PathBuf> {
    fs::read_link(format!("/proc/{pid}/ns/net")).ok()
}

/// Whether process `pid` runs: not gone, nor a zombie.
fn runs(pid: Pid) -> bool {
    process::stat(pid).is_some_and(|stat| !stat.zombie())
}

pub(crate) fn start_holder() -> Result<Pid, String> {
    let own = fs::read_link("/proc/self/ns/net").map_err(|e| e.to_string())?;
    // `unshare` becomes `sleep`, keeping its pid.
    let mut unshare = Command::new("unshare");
    unshare.args(["--user", "--map-current-user", "--net", "sleep", "infinity"]);
    let pid = process::spawn_detached(&mut unshare, None)
        .map_err(|why| format!("Couldn't start its network: {why}"))?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        if network_of(&pid.0.to_string()).is_some_and(|net| net != own) && runs(pid) {
            return Ok(pid);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Most likely this system doesn't let a user make namespaces.
    Err("Couldn't start its network: unshare made no namespace".to_owned())
}

/// The script starting what keeps the namespaces there, and saying its pid and
/// `/proc` stat line. A background job here is no group leader, so `setsid` runs
/// `unshare` in place, and it becomes `sleep`: the pid stays.
pub(crate) const HOLDER_SCRIPT: &str = "own=$(readlink /proc/$$/ns/net)\n\
setsid unshare --user --map-current-user --net sleep infinity </dev/null >/dev/null 2>&1 &\n\
p=$!\n\
i=0\n\
while [ \"$i\" -lt 150 ]; do\n\
net=$(readlink /proc/$p/ns/net 2>/dev/null)\n\
if [ -n \"$net\" ] && [ \"$net\" != \"$own\" ]; then echo \"$p\"; cat /proc/$p/stat; exit 0; fi\n\
sleep 0.02\n\
i=$((i+1))\n\
done\n\
kill \"$p\" 2>/dev/null\n\
exit 3\n";

/// The script starting pasta there, its output in file `log`, and saying its pid
/// and `/proc` stat line once it stayed a moment. Nothing more once it is gone.
pub(crate) fn proxy_script(args: &[String], log: &str) -> String {
    let args: Vec<String> = args.iter().map(|arg| quote(arg)).collect();
    format!(
        "setsid pasta {} </dev/null >{} 2>&1 &\np=$!\nsleep 0.3\necho \"$p\"\ncat /proc/$p/stat 2>/dev/null\nexit 0\n",
        args.join(" "),
        quote(log),
    )
}

pub(crate) fn proxy_args(holder: u32, tcp: &str, udp: &str) -> Vec<String> {
    let mut args: Vec<String> = ["-f", "--config-net", "-t", "none", "-u", "none"]
        .map(str::to_owned)
        .to_vec();
    args.extend(["-T".to_owned(), tcp.to_owned()]);
    args.extend(["-U".to_owned(), udp.to_owned()]);
    args.extend([
        "--no-netns-quit".to_owned(),
        "--userns".to_owned(),
        format!("/proc/{holder}/ns/user"),
        "--netns".to_owned(),
        format!("/proc/{holder}/ns/net"),
    ]);
    args
}

pub(crate) fn enter_args(holder: u32) -> Vec<String> {
    ["--user", "--net", "--preserve-credentials", "-t"]
        .map(str::to_owned)
        .into_iter()
        .chain([holder.to_string(), "--".to_owned()])
        .collect()
}

pub(crate) fn end_inside(holder: Pid, wait: Duration) {
    let Some(net) = network_of(&holder.0.to_string()) else {
        return;
    };
    // Never what gerdr is in: that is everything else on the machine, as a holder
    // that isn't one would have it.
    if network_of("self").is_none_or(|own| own == net) {
        tracing::error!("a sandbox's holder is in this machine's own network: nothing ended");
        return;
    }
    let inside = || -> Vec<Pid> {
        // A folder that can't be listed leaves nothing to end.
        (process::list().into_iter())
            .filter(|pid| *pid != holder)
            .filter(|pid| runs(*pid))
            .filter(|pid| network_of(&pid.0.to_string()).as_ref() == Some(&net))
            .collect()
    };
    // `signal` never sends to init or a whole group.
    for pid in inside() {
        // A process gone meanwhile is no matter.
        let _ = process::signal(pid, Signal::End);
    }
    let started = Instant::now();
    while started.elapsed() < wait && !inside().is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
}
