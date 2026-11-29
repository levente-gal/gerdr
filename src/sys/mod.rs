//! The system under gerdr: the clock, paths, processes, the keyring, the
//! clipboard, notifications and sounds, the host compositor's focus.

pub(crate) mod activate;
pub(crate) mod clipboard;
pub(crate) mod clock;
pub(crate) mod host_idle;
pub(crate) mod inotify_limit;
pub(crate) mod keyring;
pub(crate) mod notify;
pub(crate) mod paths;
pub(crate) mod port_holder;
pub(crate) mod process;
pub(crate) mod sound;
pub(crate) mod system_theme;
