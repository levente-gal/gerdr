//! The network of this machine as its processes use it: what holds a TCP
//! port, so a message about a taken port can say what to stop; and the
//! ports a process's network has listening.
//!
//! Only this user's processes can be told: another user's sockets show,
//! but their open files can't be read. Then nothing is named.
//!
//! The OS seam for the network (ADR 0017).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::path::Path;

use crate::sys::process::Pid;

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// A process listening on a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub pid: i32,
    /// Its command line, the program by its file name only.
    pub command: String,
    /// The folder it runs in.
    pub dir: Option<std::path::PathBuf>,
}

/// The longest command line said, in characters.
const COMMAND_CHARS: usize = 48;
/// The longest folder said, in characters.
const DIR_CHARS: usize = 40;

/// The process listening on `port` in this machine's network, if one of this
/// user's is. A few milliseconds' worth of looking.
pub fn holder_of(port: u16) -> Option<Holder> {
    imp::holder_of(port)
}

/// The TCP ports listening in the network process `pid` is in, each with
/// whether it is bound to loopback only; none once it is gone.
pub fn listening(pid: Pid) -> Vec<(u16, bool)> {
    imp::listening(pid)
}

/// The ports listening in `table`, a TCP table as Linux prints it
/// (`/proc/net/tcp` or `tcp6`, here or read from another machine), each
/// with whether it is bound to loopback only.
pub fn listening_rows(table: &str) -> Vec<(u16, bool)> {
    const LISTEN: &str = "0A";
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let local = fields.nth(1)?;
            let state = fields.nth(1)?;
            let (address, port) = local.rsplit_once(':')?;
            let port = u16::from_str_radix(port, 16).ok()?;
            (state == LISTEN).then(|| (port, loopback(address)))
        })
        .collect()
}

/// Whether `hex`, an address of `/proc/<pid>/net/tcp` or `tcp6`, is in
/// 127.0.0.0/8, `::1` or 127/8 mapped into IPv6. The kernel prints it as
/// words of 32 bits in its own byte order.
fn loopback(hex: &str) -> bool {
    use std::net::{Ipv4Addr, Ipv6Addr};
    let word = |at: usize| {
        let word = hex.get(at..at + 8)?;
        u32::from_str_radix(word, 16).ok().map(u32::to_ne_bytes)
    };
    match hex.len() {
        8 => word(0).is_some_and(|bytes| Ipv4Addr::from(bytes).is_loopback()),
        32 => {
            let mut bytes = [0u8; 16];
            for (at, chunk) in bytes.chunks_mut(4).enumerate() {
                let Some(word) = word(at * 8) else {
                    return false;
                };
                chunk.copy_from_slice(&word);
            }
            let ip = Ipv6Addr::from(bytes);
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
        }
        _ => false,
    }
}

/// A `/proc/<pid>/cmdline` as it reads to a person: the program by its file
/// name, then its arguments, cut at `COMMAND_CHARS`.
pub(crate) fn command_line(raw: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    let mut args = text.split('\0').filter(|a| !a.is_empty());
    let program = args.next()?;
    let program = Path::new(program)
        .file_name()
        .map_or(program.into(), |n| n.to_string_lossy());
    let line = std::iter::once(program.as_ref())
        .chain(args)
        .collect::<Vec<_>>()
        .join(" ");
    Some(match line.char_indices().nth(COMMAND_CHARS) {
        Some((cut, _)) => format!("{}\u{2026}", line[..cut].trim_end()),
        None => line,
    })
}

impl Holder {
    /// How a message names it: `python manage.py runserver (pid 4242,
    /// ~/app)`.
    pub fn named(&self) -> String {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        match &self.dir {
            Some(dir) => format!(
                "{} (pid {}, {})",
                self.command,
                self.pid,
                crate::sys::paths::display(dir, home.as_deref(), DIR_CHARS)
            ),
            None => format!("{} (pid {})", self.command, self.pid),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, TcpListener};

    use super::*;

    #[test]
    fn a_command_line_reads_by_the_program_name_and_is_cut() {
        let raw = b"/home/x/.venv/bin/python\0manage.py\0runserver\x000.0.0.0:9001\0";
        assert_eq!(
            command_line(raw).as_deref(),
            Some("python manage.py runserver 0.0.0.0:9001")
        );
        let long = format!("/bin/node\0{}\0", "a".repeat(80));
        let cut = command_line(long.as_bytes()).unwrap();
        assert_eq!(cut.chars().count(), COMMAND_CHARS + 1);
        assert!(cut.ends_with('\u{2026}'));
        assert_eq!(command_line(b""), None);
    }

    // Windows has no way to tell this yet.
    #[cfg(unix)]
    #[test]
    fn a_port_this_process_listens_on_is_held_by_it() {
        let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let holder = holder_of(port).expect("this test listens on it");
        assert_eq!(holder.pid, std::process::id() as i32);
        assert!(holder.dir.is_some());
        assert!(
            holder.named().contains(&format!("(pid {}", holder.pid)),
            "{}",
            holder.named()
        );
        drop(held);
        assert_eq!(holder_of(port), None);
    }

    #[test]
    #[cfg(target_endian = "little")]
    fn ports_bound_to_loopback_are_told_apart() {
        let table =
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid
   0: 0100007F:240D 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000
   1: 0301007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000
   2: 00000000:1068 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000
   3: 0A00A8C0:0050 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000
";
        let wide = [(9229, true), (8080, true), (4200, false), (80, false)];
        assert_eq!(listening_rows(table), wide);
        let six =
            "  sl  local_address                         remote_address                        st
   0: 00000000000000000000000001000000:240D 00000000000000000000000000000000:0000 0A
   1: 0000000000000000FFFF00000100007F:1F90 00000000000000000000000000000000:0000 0A
   2: 00000000000000000000000000000000:1068 00000000000000000000000000000000:0000 0A
   3: 0000000000000000FFFF00000A00A8C0:0050 00000000000000000000000000000000:0000 0A
";
        assert_eq!(listening_rows(six), wide);
    }
}
