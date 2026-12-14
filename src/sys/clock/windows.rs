//! The local time on Windows: the C runtime's `_localtime64_s` and
//! `_mktime64`, which read the system's time zone.

use super::Local;

unsafe extern "C" {
    // `libc` declares no `mktime` for Windows.
    #[link_name = "_mktime64"]
    fn mktime64(tm: *mut libc::tm) -> i64;
}

pub(crate) fn local(secs: u64) -> Option<Local> {
    let time = libc::time_t::try_from(secs).ok()?;
    // SAFETY: `localtime_s` writes only to the `tm` it is given, and an
    // all-zero `tm` is a valid one.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_s(&mut tm, &time) != 0 {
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
    // SAFETY: an all-zero `tm` is a valid one; `_mktime64` only reads and
    // normalises the `tm` it is given.
    let at = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = local.year - 1900;
        tm.tm_mon = local.month - 1;
        tm.tm_mday = local.day;
        tm.tm_hour = local.hour;
        tm.tm_min = local.minute;
        tm.tm_sec = local.second;
        // Daylight saving time is for `_mktime64` to work out.
        tm.tm_isdst = -1;
        mktime64(&mut tm)
    };
    (at != -1).then_some(at)
}
