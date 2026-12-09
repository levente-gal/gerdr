//! The network on Linux: what `/proc` says of sockets.

use super::{Holder, command_line, listening_rows};
use crate::sys::process::Pid;
use std::fs;

/// The process listening on `port` in this machine's network, if one of this
/// user's is. Reads `/proc` only, a few milliseconds' worth.
pub(crate) fn holder_of(port: u16) -> Option<Holder> {
    let mut sockets = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        // Unreadable: no socket of that kind can be told.
        let text = fs::read_to_string(table).unwrap_or_default();
        sockets.extend(listening_sockets(&text, port));
    }
    if sockets.is_empty() {
        return None;
    }
    let names: Vec<String> = sockets
        .iter()
        .map(|inode| format!("socket:[{inode}]"))
        .collect();
    // A folder that can't be listed has no process to name.
    let mut pids: Vec<i32> = (fs::read_dir("/proc").into_iter().flatten().flatten())
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    pids.sort_unstable();
    let pid = pids.into_iter().find(|pid| {
        // Another user's: its open files can't be read, so it isn't told.
        let fds = fs::read_dir(format!("/proc/{pid}/fd"))
            .into_iter()
            .flatten()
            .flatten();
        fds.filter_map(|fd| fs::read_link(fd.path()).ok())
            .any(|link| link.to_str().is_some_and(|l| names.iter().any(|n| n == l)))
    })?;
    let raw = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let command = command_line(&raw)
        .or_else(|| {
            Some(
                fs::read_to_string(format!("/proc/{pid}/comm"))
                    .ok()?
                    .trim()
                    .to_owned(),
            )
        })
        .filter(|c| !c.is_empty())?;
    let dir = fs::read_link(format!("/proc/{pid}/cwd")).ok();
    Some(Holder { pid, command, dir })
}

/// The inodes of the sockets listening on `port` in `table`, the text of a
/// `/proc/net/tcp` or `tcp6`.
fn listening_sockets(table: &str, port: u16) -> Vec<u64> {
    const LISTEN: &str = "0A";
    (table.lines().skip(1))
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let local = fields.get(1)?;
            let at = u16::from_str_radix(local.rsplit_once(':')?.1, 16).ok()?;
            let inode = fields.get(9)?.parse().ok()?;
            (at == port && *fields.get(3)? == LISTEN && inode != 0).then_some(inode)
        })
        .collect()
}

pub(crate) fn listening(pid: Pid) -> Vec<(u16, bool)> {
    let mut ports = Vec::new();
    for table in ["tcp", "tcp6"] {
        let path = format!("/proc/{}/net/{table}", pid.0);
        // Unreadable counts as nothing listening: the process just ended.
        let text = fs::read_to_string(path).unwrap_or_default();
        ports.extend(listening_rows(&text));
    }
    ports
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_listening_socket_on_that_port_is_read() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
            0: 00000000:2329 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0\n\
            1: 0100007F:2329 0100007F:9C40 01 00000000:00000000 00:00000000 00000000  1000        0 5151 1 0\n\
            2: 00000000:1F91 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 6161 1 0\n";
        assert_eq!(listening_sockets(table, 9001), [4242]);
        assert_eq!(listening_sockets(table, 8081), [6161]);
        assert!(listening_sockets(table, 80).is_empty());
    }
}
