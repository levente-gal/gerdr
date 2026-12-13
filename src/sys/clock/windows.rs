//! The local time on Windows: not read yet, so callers fall back as they do
//! when the system can't tell (`ago` instead of a date, noon for the hour).

use super::Local;

pub(crate) fn local(_secs: u64) -> Option<Local> {
    None
}

pub(crate) fn secs(_local: &Local) -> Option<i64> {
    None
}
