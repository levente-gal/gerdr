//! The network on Windows: not read yet. A taken port's message names no
//! process, and a sandbox's listening ports aren't found.

use super::Holder;
use crate::sys::process::Pid;

pub(crate) fn holder_of(_port: u16) -> Option<Holder> {
    None
}

pub(crate) fn listening(_pid: Pid) -> Vec<(u16, bool)> {
    Vec::new()
}
