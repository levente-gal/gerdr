//! The flow daemon's link to the flow daemon of another machine: what a
//! feature moving between them asks of that machine, with no desktop open
//! there.
//!
//! It goes over the machine's link: a forward from a socket here to the
//! daemon's socket there, on the same SSH master. Nothing answering there,
//! the daemon is started there, as a desktop there would start it. One of
//! another protocol is refused, and said: the user updates one of the two.
//! Lost, it is tried again, with longer waits; what runs there goes on.
//!
//! While it is up, what this daemon asks of that one goes through `Peer`: how
//! the panes there stand (`flow::Request::View`), and what a feature moving
//! asks of its writer (`flow::Request::Lease`).

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    flow::{PROTOCOL, Reply, client::Conn},
    machines::{COMMAND, LinkInfo, in_sh, over_master, run},
    panes::desktop::shell_quote,
};

/// The link to a machine's flow daemon, while it is up: what asks it
/// something, from any thread.
#[derive(Clone, Default)]
pub(crate) struct Peer(Arc<Mutex<Option<Conn>>>);

impl std::fmt::Debug for Peer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Peer")
    }
}

impl Peer {
    /// Ask `asked`, waiting up to `wait` (ADR 0038): its answer, or why not.
    /// A link that fails is let go, and tried again (`hold`).
    pub(crate) fn ask<A: crate::flow::ask::Asked>(
        &self,
        asked: A,
        wait: Duration,
    ) -> Result<A::Answer, crate::flow::ask::Failed> {
        crate::flow::ask::ask(asked, |request| self.call(request, wait))
    }

    /// Send `request`, waiting up to `wait`: its reply, or why there is none.
    fn call(&self, request: &crate::flow::Request, wait: Duration) -> Result<Reply, String> {
        let mut held = self.0.lock().map_err(|_| "its link broke".to_owned())?;
        let Some(conn) = held.as_mut() else {
            return Err("its link closed".to_owned());
        };
        conn.call(request, wait).map_err(|err| {
            *held = None;
            err.to_string()
        })
    }

    /// Whether it is up.
    pub(crate) fn up(&self) -> bool {
        self.0.lock().is_ok_and(|held| held.is_some())
    }

    fn set(&self, conn: Option<Conn>) {
        if let Ok(mut held) = self.0.lock() {
            *held = conn;
        }
    }
}

/// How the link to a machine's flow daemon stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowStanding {
    /// Trying it.
    Connecting,
    /// Up, to a daemon of gerdr `version`.
    Up { version: String },
    /// That daemon speaks another protocol: it is gerdr `there`.
    OtherVersion { there: String },
    /// No gerdr is installed there.
    NoGerdr,
    /// It can't be reached now: why. Tried again.
    Down(String),
}

impl FlowStanding {
    /// What the user is told of machine `name`'s, if anything.
    pub(crate) fn trouble(&self, name: &str) -> Option<String> {
        let here = env!("CARGO_PKG_VERSION");
        match self {
            Self::Connecting | Self::Up { .. } => None,
            Self::OtherVersion { there } => Some(format!(
                "{name} runs gerdr {there}, this one {here}: update it"
            )),
            Self::NoGerdr => Some(format!(
                "{name} has no gerdr installed: features written there move only while gerdr is open there"
            )),
            Self::Down(why) => Some(format!("{name}'s gerdr can't be reached: {why}")),
        }
    }
}

/// How long the daemon there gets to start.
const START: Duration = Duration::from_secs(15);
/// How often a link up is asked whether it still is.
const PING: Duration = Duration::from_secs(10);
/// The first wait before trying again, and the longest.
const RETRY_FIRST: Duration = Duration::from_secs(5);
const RETRY_MOST: Duration = Duration::from_secs(300);

/// Hold the link to the flow daemon of the machine at `target`, up as
/// `info`, until `stop`; say how it stands each time it changes.
pub(crate) fn hold(
    target: &str,
    info: &LinkInfo,
    peer: &Peer,
    stop: &AtomicBool,
    tell: impl Fn(FlowStanding),
) {
    let local = info.socket.with_extension("flow");
    let mut wait = RETRY_FIRST;
    let mut last = None;
    let mut say = |standing: FlowStanding| {
        if last.as_ref() != Some(&standing) {
            tell(standing.clone());
            last = Some(standing);
        }
    };
    say(FlowStanding::Connecting);
    while !stop.load(Ordering::Relaxed) {
        let standing = match connect(target, info, &local, stop) {
            Ok((conn, version)) => {
                peer.set(Some(conn));
                say(FlowStanding::Up { version });
                wait = RETRY_FIRST;
                let why = held(peer, stop);
                peer.set(None);
                FlowStanding::Down(why)
            }
            Err(standing) => standing,
        };
        if stop.load(Ordering::Relaxed) {
            break;
        }
        say(standing);
        let until = Instant::now() + wait;
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
        }
        wait = (wait * 2).min(RETRY_MOST);
    }
    let _ = std::fs::remove_file(&local);
}

/// The socket of the flow daemon there.
fn socket_there(runtime: &str) -> String {
    format!("{runtime}/gerdr/flow.sock")
}

/// Reach the daemon there through `local`, starting it if need be.
fn connect(
    target: &str,
    info: &LinkInfo,
    local: &Path,
    stop: &AtomicBool,
) -> Result<(Conn, String), FlowStanding> {
    let site = &info.site;
    if site.runtime.is_empty() {
        return Err(FlowStanding::Down("it has no runtime folder".into()));
    }
    let mut forward = over_master(&info.control, target);
    forward
        .args(["-o", "StreamLocalBindUnlink=yes", "-O", "forward", "-L"])
        .arg(format!(
            "{}:{}",
            local.display(),
            socket_there(&site.runtime)
        ));
    match run(forward, COMMAND, stop) {
        Ok(out) if out.status.success() => {}
        Ok(_) => return Err(FlowStanding::Down("SSH refused the way to it".into())),
        Err(failure) => return Err(FlowStanding::Down(failure.why())),
    }
    if let Ok(hello) = Conn::hello_at(local) {
        return said_hello(hello);
    }
    let Some(gerdr) = &site.gerdr else {
        return Err(FlowStanding::NoGerdr);
    };
    start_there(target, info, gerdr, stop)?;
    let start = Instant::now();
    loop {
        if let Ok(hello) = Conn::hello_at(local) {
            return said_hello(hello);
        }
        if stop.load(Ordering::Relaxed) || start.elapsed() > START {
            return Err(FlowStanding::Down("its flow daemon didn't start".into()));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// What the daemon there said hello with: one of another protocol isn't
/// spoken to.
fn said_hello((conn, reply): (Conn, Reply)) -> Result<(Conn, String), FlowStanding> {
    match reply {
        Reply::Hello {
            protocol, version, ..
        } if protocol != PROTOCOL => {
            let there = match version.is_empty() {
                true => format!("of protocol {protocol}"),
                false => version,
            };
            Err(FlowStanding::OtherVersion { there })
        }
        Reply::Hello { version, .. } => Ok((conn, version)),
        other => Err(FlowStanding::Down(format!("it answered {other:?}"))),
    }
}

/// Start the flow daemon there, in a login shell as its desktop would
/// have it, logging where a desktop's start logs.
fn start_there(
    target: &str,
    info: &LinkInfo,
    gerdr: &str,
    stop: &AtomicBool,
) -> Result<(), FlowStanding> {
    let dir = format!("{}/gerdr", info.site.runtime);
    let daemon = format!(
        "mkdir -p {dir} && setsid -f {} {} </dev/null >>{}/flow.log 2>&1",
        shell_quote(gerdr),
        crate::flow::COMMAND,
        shell_quote(&dir),
        dir = shell_quote(&dir),
    );
    let script = format!("exec \"${{SHELL:-/bin/sh}}\" -lc {}", shell_quote(&daemon));
    let mut start = over_master(&info.control, target);
    start.arg(in_sh(&script));
    match run(start, COMMAND, stop) {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(FlowStanding::Down(format!(
            "starting its flow daemon: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
        Err(failure) => Err(FlowStanding::Down(failure.why())),
    }
}

/// Hold the link while it answers: why it stopped.
fn held(peer: &Peer, stop: &AtomicBool) -> String {
    let hello = crate::flow::Request::Hello {
        protocol: PROTOCOL,
        display: None,
        kind: crate::flow::ClientKind::Desktop,
    };
    let mut asked = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
        if asked.elapsed() < PING {
            continue;
        }
        asked = Instant::now();
        if let Err(why) = peer.call(&hello, PING) {
            return why;
        }
    }
    "stopped".into()
}

/// `hold`, on a thread of its own.
pub(crate) fn spawn(
    target: String,
    info: LinkInfo,
    peer: Peer,
    stop: Arc<AtomicBool>,
    tell: impl Fn(FlowStanding) + Send + 'static,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("machine flow".into())
        .spawn(move || hold(&target, &info, &peer, &stop, tell))
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_user_can_act_on_is_told() {
        assert_eq!(FlowStanding::Connecting.trouble("box"), None);
        let up = FlowStanding::Up {
            version: "1".into(),
        };
        assert_eq!(up.trouble("box"), None);
        let other = FlowStanding::OtherVersion {
            there: "0.1".into(),
        };
        let told = other.trouble("box").unwrap();
        assert!(told.starts_with("box runs gerdr 0.1, this one ") && told.ends_with(": update it"));
        assert!(
            FlowStanding::NoGerdr
                .trouble("box")
                .unwrap()
                .starts_with("box has no gerdr")
        );
    }

    #[test]
    fn a_daemon_of_another_protocol_is_refused() {
        let other = Reply::Hello {
            protocol: PROTOCOL + 1,
            boot: 1,
            build: String::new(),
            version: "9.9.9".into(),
        };
        let (a, _b) = crate::sys::ipc::Stream::pair().unwrap();
        let conn = Conn::for_test(a);
        let Err(FlowStanding::OtherVersion { there }) = said_hello((conn, other)) else {
            panic!("spoken to");
        };
        assert_eq!(there, "9.9.9");
    }
}
