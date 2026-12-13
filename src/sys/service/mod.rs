//! The user's service manager: a program run in a group whose memory is
//! capped, and the user's own services started and stopped.
//!
//! The OS seam for services (ADR 0017). On Linux it is the user's systemd.

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use crate::sys::process::Pid;
use std::process::Command;

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// The command running `program` in `group`, a group of the user's whose
/// memory is capped at `memory_high` (`MemoryHigh=60%`): what runs in it
/// gives back its own memory under pressure first. The process stays
/// `program`'s, its pid, session and env as spawned. Plain `program` when
/// the service manager doesn't take the cap; `what` names it in the
/// warning that says so.
pub fn capped(program: &str, group: &str, memory_high: &str, what: &str) -> Command {
    imp::capped(program, group, memory_high, what)
}

/// Start, stop or restart (`verb`) the user's service `unit`, waiting for
/// it. Why not, in the service manager's words.
pub fn user_unit(verb: &str, unit: &str) -> Result<(), String> {
    imp::user_unit(verb, unit)
}

/// Whether process `pid` runs as the user's service `unit`.
pub fn in_unit(pid: Pid, unit: &str) -> bool {
    imp::in_unit(pid, unit)
}
