//! Desktop notifications, for agents that want attention while their pane is
//! out of sight. They go to the host's notification daemon over the session
//! bus, on a connection the event loop polls like any other source: there is
//! no thread or process waiting for the user to answer.
//!
//! The OS seam for notifications (ADR 0017). `Notifier::fd` gives the
//! descriptor the desktop's event loop polls (as `watch` and `ipc` do):
//! the event loop is the frontend's.

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// gerdr's connection to the notification daemon: `connect`, `send`,
/// `dispatch` for the clicks, `fd` to poll, `set_settings`.
pub use imp::Notifier;

/// A click on one of gerdr's notifications.
pub struct Click {
    /// The notification's key.
    pub key: String,
    /// The daemon's token to raise gerdr's window with, if it sent one.
    pub token: Option<String>,
}
