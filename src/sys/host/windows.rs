//! The host on Windows: its name only, so far. Without a boot time or
//! clock ticks, process start times are unknown; without a kernel uuid,
//! callers make their own random ids.

pub(crate) fn load() -> Option<f64> {
    None
}

pub(crate) fn hostname() -> Option<String> {
    std::env::var("COMPUTERNAME").ok().filter(|name| !name.is_empty())
}

pub(crate) fn boot_time() -> Option<u64> {
    None
}

pub(crate) fn clock_ticks() -> u64 {
    100
}

pub(crate) fn random_id() -> String {
    String::new()
}
