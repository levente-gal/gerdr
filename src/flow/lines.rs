//! What the daemon types to agents itself, while no desktop runs their
//! project's flow (a desktop types its own: `Gerdr::drive`). One thread,
//! with one agent driver per herdr session, keeps the lines to each pane
//! in order, as the desktop's does.

use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

use crate::chat::{
    LineFor,
    drive::{Act, Done, Driver, Facts},
};
use crate::panes::herdr::Herdr;

/// How often the drivers look at the lines they typed.
const TICK: Duration = Duration::from_secs(1);

/// `act` for the agent in `pane` of the herdr session at `socket`.
pub(super) struct Job {
    pub socket: PathBuf,
    pub pane: String,
    pub act: Act,
    pub then: LineFor,
    /// What the daemon knows of the agent, for the driver's guard.
    pub facts: Facts,
}

/// What came of the lines.
pub(super) enum Went {
    /// `act` on `pane`'s agent went as `sent` says.
    Acted {
        pane: String,
        act: Act,
        then: LineFor,
        sent: Result<Done, String>,
    },
    /// The agent in this pane never took the line typed to it.
    Ignored(String),
}

/// The daemon's lines thread: where its jobs go, and the panes whose
/// lines their agents haven't taken yet.
pub(super) struct Lines {
    pub tx: mpsc::Sender<Job>,
    pub watched: Arc<Mutex<BTreeSet<String>>>,
    /// The project of each pane typed to, for what is said of it.
    pub projects: HashMap<String, String>,
}

impl Lines {
    /// The panes with lines not taken yet.
    pub fn watched(&self) -> BTreeSet<String> {
        (self.watched.lock().unwrap_or_else(PoisonError::into_inner)).clone()
    }
}

/// Start the lines thread: what comes of each job goes to `went`.
pub(super) fn start(went: impl Fn(Went) + Send + 'static) -> std::io::Result<Lines> {
    let (tx, rx) = mpsc::channel::<Job>();
    let watched = Arc::new(Mutex::new(BTreeSet::new()));
    let kept = watched.clone();
    std::thread::Builder::new()
        .name("flow lines".into())
        .spawn(move || {
            let mut drivers: HashMap<PathBuf, Driver<Herdr>> = HashMap::new();
            loop {
                match rx.recv_timeout(TICK) {
                    Ok(Job {
                        socket,
                        pane,
                        act,
                        then,
                        facts,
                    }) => {
                        let driver = (drivers.entry(socket.clone()))
                            .or_insert_with(|| Driver::new(Herdr::on_socket(socket)));
                        let sent = driver.act(&pane, facts, None, act.clone());
                        let sent = sent.map_err(|refusal| refusal.said);
                        went(Went::Acted {
                            pane,
                            act,
                            then,
                            sent,
                        });
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        for driver in drivers.values_mut() {
                            for pane in driver.tick(Instant::now(), |_| false) {
                                went(Went::Ignored(pane));
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                let now: BTreeSet<String> = drivers.values().flat_map(Driver::watched).collect();
                *kept.lock().unwrap_or_else(PoisonError::into_inner) = now;
            }
        })?;
    Ok(Lines {
        tx,
        watched,
        projects: HashMap::new(),
    })
}
