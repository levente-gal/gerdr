//! Notifications on Windows: none yet. `connect` fails, so the callers go
//! on without, as on a Linux with no notification daemon.

use super::Click;
use crate::config::Notifications;

/// gerdr's connection to the notification daemon: there is none, so no
/// value of it can be made.
pub enum Notifier {}

impl Notifier {
    /// No notifications on this system.
    pub fn connect(_settings: Notifications) -> Result<Self, String> {
        Err("no notifications on Windows yet".into())
    }

    pub fn set_settings(&mut self, _settings: Notifications) {
        match *self {}
    }

    pub fn send(&mut self, _key: &str, _summary: &str, _body: &str) {
        match *self {}
    }

    pub fn dispatch(&mut self) -> Result<Vec<Click>, ()> {
        match *self {}
    }
}
