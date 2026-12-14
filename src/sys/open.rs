//! Opening a file or an address in the app the desktop has for it.
//!
//! The OS seam for opening (ADR 0017).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::process::Command;

/// The program opening what it is given in the desktop's app for it, for a
/// command line that names it.
#[cfg(target_os = "linux")]
pub const PROGRAM: &str = "xdg-open";

/// Explorer opens an address in the default browser and a file in its app.
#[cfg(windows)]
pub const PROGRAM: &str = "explorer";

/// `PROGRAM` opening `target`, a file or an address.
pub fn command(target: &str) -> Command {
    let mut cmd = Command::new(PROGRAM);
    cmd.arg(target);
    cmd
}
