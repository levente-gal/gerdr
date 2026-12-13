//! Isolation on Windows: none yet. A sandbox's network can't be started,
//! so starting one fails with words that say so.

use super::Isolation;
use crate::sys::process::Pid;
use std::time::Duration;

pub(crate) const ISOLATION: Isolation = Isolation::None;
pub(crate) const TOOLS: &[&str] = &[];
pub(crate) const PROXY: &str = "";
pub(crate) const ENTER: &str = "";
pub(crate) const HOLDER_SCRIPT: &str = "";

pub(crate) fn start_holder() -> Result<Pid, String> {
    Err("Windows can't give a sandbox a network of its own yet".into())
}

pub(crate) fn proxy_script(_args: &[String], _log: &str) -> String {
    String::new()
}

pub(crate) fn proxy_args(_holder: u32, _tcp: &str, _udp: &str) -> Vec<String> {
    Vec::new()
}

pub(crate) fn enter_args(_holder: u32) -> Vec<String> {
    Vec::new()
}

/// Nothing runs inside a network that was never started.
pub(crate) fn end_inside(_holder: Pid, _wait: Duration) {}
