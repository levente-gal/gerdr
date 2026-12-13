//! Services on Windows: none. Programs run uncapped, and the user's
//! services can't be started or stopped from gerdr.

use crate::sys::process::Pid;
use std::process::Command;

pub(crate) fn capped(program: &str, _group: &str, _memory_high: &str, _what: &str) -> Command {
    Command::new(program)
}

pub(crate) fn user_unit(_verb: &str, unit: &str) -> Result<(), String> {
    Err(format!("Windows has no user service {unit}"))
}

pub(crate) fn in_unit(_pid: Pid, _unit: &str) -> bool {
    false
}
