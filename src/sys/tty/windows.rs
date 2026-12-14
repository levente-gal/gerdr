//! Terminals on Windows: not read yet. Stdin isn't put in raw mode, the
//! size is the usual 24 by 80, and waiting tells nothing ready, so callers
//! look again after the timeout as they do when `poll` fails.

use crate::sys::process::Pid;
use std::time::Duration;

pub trait Waitable {}

impl<T: ?Sized> Waitable for T {}

pub(crate) struct Saved;

pub(crate) fn raw_stdin() -> Option<Saved> {
    None
}

pub(crate) fn restore(_saved: &Saved) {}

pub(crate) fn size() -> (u16, u16) {
    (24, 80)
}

pub(crate) fn is_raw(_pid: Pid) -> Option<bool> {
    None
}

pub(crate) fn wait_readable(sources: &[&dyn Waitable], timeout: Duration) -> Vec<bool> {
    std::thread::sleep(timeout);
    vec![false; sources.len()]
}

pub(crate) fn stdout_file() -> Option<std::fs::File> {
    use std::os::windows::io::AsHandle;
    let handle = std::io::stdout().as_handle().try_clone_to_owned().ok()?;
    Some(std::fs::File::from(handle))
}
