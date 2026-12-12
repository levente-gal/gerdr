//! Whether the system prefers a dark or a light look, for the System
//! theme mode. Asked of the settings portal over the session bus
//! (`org.freedesktop.portal.Settings`, key `color-scheme` in the
//! `org.freedesktop.appearance` namespace: 1 for dark, 2 for light, 0 for
//! no preference), and followed through its `SettingChanged` signal on a
//! thread of its own. Without the portal, or with no preference there,
//! GNOME's setting is read once with `gsettings`; such a desktop isn't
//! followed for changes. With no preference anywhere, the look stays as
//! it was: dark at start.
//!
//! The first read is started at once on a thread (`read`), as the portal
//! may take up to `TIMEOUT` and `gsettings` is a process: gerdr waits for
//! it only when the System mode needs it before the first terminals (see
//! `watch`).
//!
//! The OS seam for the system's look (ADR 0017).

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// The first read, started at once (`read`, `Reading::wait`), and the
/// changes followed on a thread of its own (`watch`).
pub use imp::{Reading, read, watch};
