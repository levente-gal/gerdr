//! A sandbox's own network: a process (the holder) keeps a network of its
//! own alive, a proxy leads chosen ports between it and the host's, and
//! commands are run inside it. What runs inside reaches no service of the
//! host's but those led in.
//!
//! The OS seam for isolation (ADR 0017). Not every system can: there
//! `isolation` says `None`, and a sandbox runs with the host's network
//! (one at a time, as their ports would clash).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use crate::sys::process::Pid;
use std::process::Command;
use std::time::Duration;

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// How far a sandbox can be kept from the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isolation {
    /// A network of its own, its ports led to the host's by the proxy.
    Full,
    /// The host's network.
    None,
}

/// How far this system can keep a sandbox from the host, the tools in
/// `TOOLS` installed.
pub fn isolation() -> Isolation {
    imp::ISOLATION
}

/// The programs a sandbox's own network needs, on the machine it runs on.
pub const TOOLS: &[&str] = imp::TOOLS;

/// The program leading ports between the sandbox's network and the host's.
pub const PROXY: &str = imp::PROXY;

/// The program running a command inside the network a holder keeps.
pub const ENTER: &str = imp::ENTER;

/// Start the holder here, in a session of its own (it outlives gerdr), and
/// wait until its network is its own. Its pid.
pub fn start_holder() -> Result<Pid, String> {
    imp::start_holder()
}

/// The script starting the holder on another machine, for `sh` there: it
/// says the holder's pid, then its `/proc` stat line; exit 3 when no
/// network of its own was made.
pub const HOLDER_SCRIPT: &str = imp::HOLDER_SCRIPT;

/// The arguments of `PROXY` leading ports into the network `holder` keeps:
/// TCP as `tcp` says, UDP as `udp` says (each `none`, or `<in>:<out>,…`).
pub fn proxy_args(holder: u32, tcp: &str, udp: &str) -> Vec<String> {
    imp::proxy_args(holder, tcp, udp)
}

/// The script starting `PROXY` with `args` on another machine, its output
/// in file `log`: it says the proxy's pid and its `/proc` stat line once it
/// stayed a moment, nothing once it is gone.
pub fn proxy_script(args: &[String], log: &str) -> String {
    imp::proxy_script(args, log)
}

/// The arguments of `ENTER` that run what follows them inside the network
/// `holder` keeps, as the user (`… -- program args`).
pub fn enter_args(holder: u32) -> Vec<String> {
    imp::enter_args(holder)
}

/// `ENTER` with `enter_args`: add the program and its arguments.
pub fn enter(holder: u32) -> Command {
    let mut command = Command::new(ENTER);
    command.args(enter_args(holder));
    command
}

/// `enter` as the start of a shell line: the command follows it.
pub fn enter_line(holder: u32) -> String {
    let mut line = ENTER.to_owned();
    for arg in enter_args(holder) {
        line.push(' ');
        line.push_str(&arg);
    }
    line
}

/// End every process in the network `holder` keeps but `holder`, waiting
/// `wait` at most for them to go. Nothing when the holder is in this
/// machine's own network (that is everything else on the machine).
pub fn end_inside(holder: Pid, wait: Duration) {
    imp::end_inside(holder, wait)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Sandboxes are Linux namespaces.
    #[cfg(unix)]
    #[test]
    fn a_command_enters_as_the_user() {
        assert_eq!(
            enter_line(7),
            "nsenter --user --net --preserve-credentials -t 7 --"
        );
        let args: Vec<_> = enter(7).get_args().map(|a| a.to_owned()).collect();
        assert_eq!(args.len(), 6);
    }
}
