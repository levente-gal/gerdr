//! Terminals on Windows: the console of this process, through its modes
//! and screen buffer. Another process's terminal isn't read, and waiting
//! tells nothing ready, so callers look again after the timeout as they do
//! when `poll` fails.

use crate::sys::process::Pid;
use std::time::Duration;
use windows_sys::Win32::System::Console::{
    CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_ECHO_INPUT,
    ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle,
    STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
};

pub trait Waitable {}

impl<T: ?Sized> Waitable for T {}

/// The input's mode before, and the output's when it is a console too.
pub(crate) struct Saved {
    input: CONSOLE_MODE,
    output: Option<CONSOLE_MODE>,
}

fn mode(which: STD_HANDLE) -> Option<CONSOLE_MODE> {
    let mut mode = 0;
    // SAFETY: GetStdHandle gives this process's handle; GetConsoleMode only
    // writes `mode`, and fails when the handle is no console.
    (unsafe { GetConsoleMode(GetStdHandle(which), &mut mode) } != 0).then_some(mode)
}

fn set_mode(which: STD_HANDLE, mode: CONSOLE_MODE) {
    // SAFETY: sets the mode of this process's own standard handle.
    unsafe { SetConsoleMode(GetStdHandle(which), mode) };
}

/// Keys come as they are typed, unechoed, Ctrl+C and the arrows as the
/// bytes a unix terminal sends; what is written reads escape sequences.
pub(crate) fn raw_stdin() -> Option<Saved> {
    let input = mode(STD_INPUT_HANDLE)?;
    let raw = (input & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT))
        | ENABLE_VIRTUAL_TERMINAL_INPUT;
    set_mode(STD_INPUT_HANDLE, raw);
    let output = mode(STD_OUTPUT_HANDLE);
    if let Some(output) = output {
        let vt = output | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN;
        set_mode(STD_OUTPUT_HANDLE, vt);
    }
    Some(Saved { input, output })
}

pub(crate) fn restore(saved: &Saved) {
    set_mode(STD_INPUT_HANDLE, saved.input);
    if let Some(output) = saved.output {
        set_mode(STD_OUTPUT_HANDLE, output);
    }
}

/// The rows and columns of the console window, not of its whole buffer.
pub(crate) fn size() -> (u16, u16) {
    // SAFETY: the info is read only when the call filled it.
    let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) } != 0;
    let window = info.srWindow;
    let rows = i32::from(window.Bottom) - i32::from(window.Top) + 1;
    let cols = i32::from(window.Right) - i32::from(window.Left) + 1;
    match (ok, u16::try_from(rows), u16::try_from(cols)) {
        (true, Ok(rows), Ok(cols)) if rows > 0 && cols > 0 => (rows, cols),
        _ => (24, 80),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_mode_is_set_and_put_back() {
        let Some(before) = mode(STD_INPUT_HANDLE) else {
            return; // no console here
        };
        let raw = crate::sys::tty::Raw::stdin().expect("a console");
        let now = mode(STD_INPUT_HANDLE).expect("a console");
        assert_eq!(now & (ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT), 0);
        drop(raw);
        assert_eq!(mode(STD_INPUT_HANDLE), Some(before));
    }

    #[test]
    fn a_size_is_never_zero() {
        let (rows, cols) = size();
        assert!(rows > 0 && cols > 0);
    }
}
