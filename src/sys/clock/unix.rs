//! The local time on Linux and macOS alike: `localtime_r` and `mktime`.

use super::Local;

pub(crate) fn local(secs: u64) -> Option<Local> {
    let time = libc::time_t::try_from(secs).ok()?;
    // SAFETY: `localtime_r` writes only to the `tm` it is given, and an
    // all-zero `tm` is a valid one. It is thread-safe, unlike `localtime`.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut tm).is_null() {
            return None;
        }
        tm
    };
    Some(Local {
        year: tm.tm_year + 1900,
        month: tm.tm_mon + 1,
        day: tm.tm_mday,
        hour: tm.tm_hour,
        minute: tm.tm_min,
        second: tm.tm_sec,
        weekday: tm.tm_wday,
        yearday: tm.tm_yday,
    })
}

pub(crate) fn secs(local: &Local) -> Option<i64> {
    // SAFETY: an all-zero `tm` is a valid one; `mktime` only reads and
    // normalises the `tm` it is given.
    let at = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = local.year - 1900;
        tm.tm_mon = local.month - 1;
        tm.tm_mday = local.day;
        tm.tm_hour = local.hour;
        tm.tm_min = local.minute;
        tm.tm_sec = local.second;
        // Daylight saving time is for `mktime` to work out.
        tm.tm_isdst = -1;
        libc::mktime(&mut tm)
    };
    (at != -1).then_some(at)
}
