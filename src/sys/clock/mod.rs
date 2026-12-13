//! The time now and how long things took, in the words the chrome uses;
//! and the local time, as the system's time zone has it.
//!
//! The OS seam for the clock (ADR 0017): the time zone is the system's.

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg_attr(unix, path = "unix.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// A moment as the local clock and calendar read it. Out of range fields
/// are allowed going in to `Local::secs`, which moves them on: day 32 of
/// a month is a day of the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    /// The year, in full: 2026.
    pub year: i32,
    /// The month, 1 to 12.
    pub month: i32,
    /// The day of the month, 1 to 31.
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
    /// The day of the week, 0 for Sunday.
    pub weekday: i32,
    /// The day of the year, 0 for January 1st.
    pub yearday: i32,
}

impl Local {
    /// Unix second `secs` as the local clock reads it; none when the system
    /// can't tell.
    pub fn at(secs: u64) -> Option<Self> {
        imp::local(secs)
    }

    /// Now, as the local clock reads it.
    pub fn now() -> Option<Self> {
        Self::at(now_secs())
    }

    /// The Unix second this local time is, with the fields out of range
    /// moved on and daylight saving time worked out; none when the system
    /// can't tell. `weekday` and `yearday` are not read.
    pub fn secs(&self) -> Option<i64> {
        imp::secs(self)
    }
}

/// Seconds since the Unix epoch; 0 for a clock set before it.
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// How long something took, shortly: `12s`, `2m 5s`, `1h 5m`.
pub fn took(took: Duration) -> String {
    match took.as_secs() {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m {}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, s / 60 % 60),
    }
}

/// How long `age` is, in its largest unit: `45s`, `4m`, `2h`, `3d`.
pub fn age(age: Duration) -> String {
    match age.as_secs() {
        s @ 0..60 => format!("{s}s"),
        s @ 60..3600 => format!("{}m", s / 60),
        s @ 3600..86400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86400),
    }
}

/// How long ago Unix second `then` was at `now`, for people: "just now",
/// "5m ago", "3h ago", "yesterday", "13d ago", "3w ago", …
pub fn ago(now: u64, then: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    // A clock set back puts `then` in the future.
    match now.saturating_sub(then) {
        s if s < MINUTE => "just now".to_owned(),
        s if s < HOUR => format!("{}m ago", s / MINUTE),
        s if s < DAY => format!("{}h ago", s / HOUR),
        s if s < 2 * DAY => "yesterday".to_owned(),
        // Days until two weeks: "1w ago" would hide most of 13 days.
        s if s < 14 * DAY => format!("{}d ago", s / DAY),
        s if s < 35 * DAY => format!("{}w ago", s / (7 * DAY)),
        s => format!("{}mo ago", s / (30 * DAY)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_time_goes_there_and_back() {
        let now = now_secs();
        let local = Local::now().expect("a local time");
        assert!((1..=12).contains(&local.month) && local.year >= 2024);
        assert_eq!(local.secs(), Some(now as i64));
        // Day 32 is a day of the next month.
        let later = Local {
            day: local.day + 31,
            ..local
        };
        assert!(later.secs().is_some_and(|at| at > now as i64));
    }

    #[test]
    fn took_has_hours() {
        let s = Duration::from_secs;
        assert_eq!(took(s(12)), "12s");
        assert_eq!(took(s(125)), "2m 5s");
        assert_eq!(took(s(7200)), "2h 0m");
    }

    #[test]
    fn age_is_its_largest_unit() {
        let s = Duration::from_secs;
        assert_eq!(age(s(45)), "45s");
        assert_eq!(age(s(250)), "4m");
        assert_eq!(age(s(7300)), "2h");
        assert_eq!(age(s(3 * 86400)), "3d");
    }

    #[test]
    fn ago_reads_for_people() {
        assert_eq!(ago(100, 200), "just now");
        assert_eq!(ago(10_000, 10_000 - 300), "5m ago");
        assert_eq!(ago(200_000, 200_000 - 90_000), "yesterday");
        let day = 86_400;
        assert_eq!(ago(100 * day, 87 * day), "13d ago");
        assert_eq!(ago(100 * day, 86 * day), "2w ago");
    }
}
