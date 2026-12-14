//! This machine: its name, how busy it is, when it booted, and random ids
//! from its kernel.
//!
//! The OS seam for the host (ADR 0017).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;
#[cfg(unix)]
mod unix;

/// The load average over the last minute: how many processes ran or
/// waited to, on average.
pub fn load() -> Option<f64> {
    imp::load()
}

/// The machine's host name, as its kernel has it; none when it is empty.
pub fn hostname() -> Option<String> {
    imp::hostname()
}

/// When this machine booted, in seconds since the epoch.
pub fn boot_time() -> Option<u64> {
    imp::boot_time()
}

/// The clock ticks a second that process start times count in (see
/// `process::start_time`); 100 when the system doesn't say.
pub fn clock_ticks() -> u64 {
    imp::clock_ticks()
}

/// 128 random bits or so, as a uuid with its dashes: from the kernel. Empty
/// when it gives none.
pub fn random_id() -> String {
    imp::random_id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_tells_of_itself() {
        // Windows has no load average, and its boot time isn't read yet.
        #[cfg(unix)]
        assert!(load().is_some_and(|load| load >= 0.0) && boot_time().is_some_and(|at| at > 0));
        assert!(clock_ticks() > 0);
        // Windows gives none: its caller makes one of its own.
        #[cfg(unix)]
        {
            let (one, two) = (random_id(), random_id());
            assert_eq!(one.len(), 36);
            assert_ne!(one, two);
        }
    }
}
