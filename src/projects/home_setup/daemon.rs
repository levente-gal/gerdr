//! The flow daemon's side of home setup: it does the work, and keeps and
//! sends where it stands.

use super::Ask;
use crate::flow::{Level, Reply};

impl crate::flow::Daemon {
    /// Do `ask` for project `project`'s home setup.
    pub(crate) fn home_setup(&mut self, _project: &str, _ask: Ask) -> Reply {
        Reply::Refused {
            why: "Not built yet".into(),
            level: Level::Error,
        }
    }
}
