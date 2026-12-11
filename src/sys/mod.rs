//! The system under gerdr: processes, files, folders, sockets, terminals,
//! the clock, the network, the keyring, the clipboard, notifications and
//! sounds, the host compositor's focus.
//!
//! Each OS seam is a module named by what it does, never by the tool that
//! does it on Linux (ADR 0017). Its `mod.rs` is what it offers; `unix.rs`
//! holds what Linux and macOS share, `linux.rs` what only Linux has. Code
//! outside `sys` makes no OS call of its own: `guard` holds that.
//!
//! `activate`, `clipboard` and `host_idle` are the desktop's (Wayland),
//! not the OS's; `paths` is plain text.

#[cfg(feature = "desktop")]
pub(crate) mod activate;
#[cfg(feature = "desktop")]
pub(crate) mod clipboard;
pub(crate) mod clock;
pub(crate) mod dirs;
pub(crate) mod elevate;
pub(crate) mod fs;
pub(crate) mod host;
#[cfg(feature = "desktop")]
pub(crate) mod host_idle;
pub(crate) mod ipc;
pub(crate) mod isolate;
pub(crate) mod keyring;
pub(crate) mod lock;
pub(crate) mod net;
pub(crate) mod notify;
pub(crate) mod open;
pub(crate) mod paths;
pub(crate) mod process;
pub(crate) mod remote;
pub(crate) mod service;
pub(crate) mod shell;
pub(crate) mod sound;
pub(crate) mod system_theme;
pub(crate) mod tty;
pub(crate) mod watch;

#[cfg(test)]
mod guard;
