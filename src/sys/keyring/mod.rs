//! Whether the keyring (the session's Secret Service, gnome-keyring or
//! KWallet's) is open, for the apps whose logins it locks: a Chromium's
//! cookies and saved passwords, a VS Code's sign-ins, `gh`'s token.
//!
//! Such an app that starts while the keyring is locked, or while its
//! daemon starts again after a crash, gets no key: it can't read its
//! cookies and drops them, and its logins are gone. Several asking it to
//! unlock at once, or one quitting while it answers, can crash
//! gnome-keyring itself. So gerdr holds them (see `Gerdr::launch`) until
//! the keyring is open, and asks for it once, itself.
//!
//! A thread keeps one connection to the session bus: it reads whether the
//! default collection is locked when the service comes or goes and every
//! little while, and asks to unlock it when gerdr wants (see `ask`). The
//! event loop hears of each change (see `Gerdr::watch_keyring`).
//!
//! The OS seam for the keyring (ADR 0017).

#[cfg(feature = "desktop")]
mod desktop;
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod imp;

/// What gerdr knows of the keyring; the keyring as last read (`state`);
/// asking to unlock it (`ask`). `Gerdr::watch_keyring` reads it on a
/// thread of its own.
pub use imp::{State, ask, state};
