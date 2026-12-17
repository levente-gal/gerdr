//! The agent watch: what gerdr makes over time of an agent it gave work,
//! from what herdr says of its pane. One rule set for every kind of work:
//! working or blocked is at work, gone counts only after `STABLE`, a told
//! agent's start and rest are timed from when it was told.
//!
//! Pure: the caller hands it what herdr says (`Seen`), the clock and file
//! stamps, and judges the `Look` it gives back by its work's own rules
//! (`features::stages::agents::judge` for a stage's file, `fix_round`'s
//! `compact_next`, `plan_next` and `fixes_next` for a fix round,
//! `features::retro::judge` for a retro). An agent
//! paused or on a machine out of reach isn't looked at: nothing it shows
//! says anything then.

use std::time::{Duration, Instant};

use crate::panes::herdr::AgentStatus;

/// A file's modification time (unix seconds) and length: whether it
/// changed.
pub type Stamp = (u64, u64);

/// How long a pane must be gone before its agent counts as gone: herdr may
/// only be coming back. Also how long a good file must stay unchanged to
/// count as done when herdr can't say what the agent does.
pub const STABLE: Duration = Duration::from_secs(10);
/// How long an agent must rest before its rest says anything: herdr can
/// show one idle for a moment between two steps, and one just started can
/// rest before its prompt reaches it.
pub const REST: Duration = Duration::from_secs(30);

/// The work an agent was given. New work starts its watch over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Work {
    /// Its stage's file, or its conflicts.
    #[default]
    Stage,
    /// Compacting its chat before a fix round.
    Compact,
    /// Writing a fix round's plan.
    PlanFixes,
    /// Making a fix round's fixes.
    Fixes,
    /// Writing a shipped feature's retro.
    Retro,
    /// None: only its tab is watched, for going.
    Tab,
}

impl Work {
    /// How long it may show no work after it was told before that says
    /// anything: it was too quick to see, or it never took the line.
    pub const fn starts(self) -> Duration {
        match self {
            // A chat too short to compact stays idle: the round mustn't hang.
            Self::Compact => Duration::from_secs(15),
            // A plan written needn't wait for a status that was missed.
            Self::PlanFixes => Duration::from_secs(15),
            Self::Fixes => Duration::from_secs(30),
            // Its file stamp says whether it worked (see `set_worked`).
            // Quiet that long with nothing written, a retro agent stopped.
            Self::Stage | Self::Retro => REST,
            // Not asked: only its tab is watched.
            Self::Tab => REST,
        }
    }

    /// How long it must stay quiet to count as resting when herdr can't
    /// say what it does.
    pub const fn quiet(self) -> Duration {
        match self {
            // A milestone can take minutes between one line and the next,
            // and so can a retro's reading between two proposals.
            Self::Stage | Self::Retro => Duration::from_secs(600),
            Self::Fixes => Duration::from_secs(180),
            // Judged by their file or their start: not asked.
            Self::Compact | Self::PlanFixes | Self::Tab => REST,
        }
    }
}

/// What herdr says of an agent's pane now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Its status (`None`: herdr doesn't list it).
    pub status: Option<AgentStatus>,
    /// Its pane is there.
    pub alive: bool,
}

impl Seen {
    /// It works, or waits on the user for a permission: busy either way.
    pub fn working(self) -> bool {
        working(self.status)
    }
}

/// Whether `status` is at work: working, or blocked on a permission.
pub fn working(status: Option<AgentStatus>) -> bool {
    matches!(status, Some(AgentStatus::Working | AgentStatus::Blocked))
}

/// Whether its pane is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Here,
    /// Not there, for less than `STABLE`: herdr may only be coming back.
    Leaving,
    Gone,
}

/// An agent as its watch sees it now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub status: Option<AgentStatus>,
    pub presence: Presence,
    /// Seen at work since it was given its work, or last told.
    pub worked: bool,
    /// Since it was given its work, or last told.
    pub since: Duration,
    /// Since it was last seen at work, told, or touched its file.
    pub still: Duration,
    /// Since when herdr shows it done or idle, while it does.
    pub rested: Option<Duration>,
    /// Times it was told again with nothing new from it since.
    pub told: u32,
}

impl Look {
    /// It works, or waits on a permission.
    pub fn working(&self) -> bool {
        working(self.status)
    }

    /// herdr shows it done or idle.
    pub fn resting(&self) -> bool {
        self.rested.is_some()
    }

    /// Its pane is still there, or only just left.
    pub fn alive(&self) -> bool {
        self.presence != Presence::Gone
    }

    /// Done or idle for `REST` after it worked.
    pub fn rested_after_work(&self) -> bool {
        self.worked && self.rested.is_some_and(|r| r >= REST)
    }
}

/// What gerdr keeps of an agent it gave work, while it watches it; not
/// saved: a watch seen first after a restart starts afresh.
#[derive(Clone, Debug)]
pub struct AgentWatch {
    work: Work,
    told: Instant,
    worked: bool,
    still: Instant,
    rested: Option<Instant>,
    gone: Option<Instant>,
    times: u32,
}

impl Default for AgentWatch {
    // shortcut: the clock read here, for `entry().or_default()`; every
    // watch that times its start is made with `new`.
    fn default() -> Self {
        Self::new(Work::Stage, Instant::now())
    }
}

impl AgentWatch {
    /// A watch of an agent given `work` at `now`.
    pub fn new(work: Work, now: Instant) -> Self {
        Self {
            work,
            told: now,
            worked: false,
            still: now,
            rested: None,
            gone: None,
            times: 0,
        }
    }

    pub fn work(&self) -> Work {
        self.work
    }

    /// How long ago, at `now`, it was given its work or last told.
    pub fn since(&self, now: Instant) -> Duration {
        now.duration_since(self.told)
    }

    /// Seen at work since it was given its work, or last told.
    pub fn worked(&self) -> bool {
        self.worked
    }

    /// It worked, as something else than herdr shows: its file was written
    /// since it started, or its code changed.
    pub fn set_worked(&mut self) {
        self.worked = true;
    }

    /// Whether, as last looked at, its pane was gone for `STABLE` by `now`.
    pub fn gone(&self, now: Instant) -> bool {
        self.gone
            .is_some_and(|since| now.duration_since(since) >= STABLE)
    }

    /// It was told again at `now`: its start and its rest are timed anew.
    pub fn tell(&mut self, now: Instant) {
        self.told = now;
        self.still = now;
        self.rested = None;
        self.times += 1;
    }

    /// It did something new for its work, like ticking a fix: being told
    /// to go on counts again.
    pub fn got_on(&mut self) {
        self.times = 0;
    }

    /// It touched its file at `now`: still working, whatever herdr says.
    pub fn touched(&mut self, now: Instant) {
        self.still = now;
    }

    /// It waits for its prompt at `now`: its work hasn't started yet.
    pub fn hold(&mut self, now: Instant) {
        self.told = now;
        self.still = now;
    }

    /// Look at it as herdr says it is (`seen`) at `now`.
    pub fn look(&mut self, seen: Seen, now: Instant) -> Look {
        if seen.working() {
            self.worked = true;
            self.still = now;
            self.gone = None;
        }
        let presence = match seen.alive {
            true => {
                self.gone = None;
                Presence::Here
            }
            false => match now.duration_since(*self.gone.get_or_insert(now)) < STABLE {
                true => Presence::Leaving,
                false => Presence::Gone,
            },
        };
        match seen.status {
            Some(AgentStatus::Done | AgentStatus::Idle) if seen.alive => {
                self.rested.get_or_insert(now);
            }
            // Gone, its rest stays as it was: it may only be coming back.
            _ if !seen.alive => {}
            _ => self.rested = None,
        }
        Look {
            status: seen.status,
            presence,
            worked: self.worked,
            since: now.duration_since(self.told),
            still: now.duration_since(self.still),
            rested: self.rested.map(|r| now.duration_since(r)),
            told: self.times,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKING: Seen = Seen {
        status: Some(AgentStatus::Working),
        alive: true,
    };
    const BLOCKED: Seen = Seen {
        status: Some(AgentStatus::Blocked),
        alive: true,
    };
    const DONE: Seen = Seen {
        status: Some(AgentStatus::Done),
        alive: true,
    };
    const UNKNOWN: Seen = Seen {
        status: None,
        alive: true,
    };
    const GONE: Seen = Seen {
        status: None,
        alive: false,
    };

    fn at(t0: Instant, secs: u64) -> Instant {
        t0 + Duration::from_secs(secs)
    }

    #[test]
    fn working_or_blocked_is_work_and_ends_a_rest() {
        let t0 = Instant::now();
        let mut w = AgentWatch::new(Work::Fixes, t0);
        assert!(!w.look(DONE, t0).worked, "resting first is no work");
        assert!(w.look(BLOCKED, at(t0, 1)).worked);
        let look = w.look(DONE, at(t0, 2));
        assert_eq!(look.rested, Some(Duration::ZERO));
        assert_eq!(look.still, Duration::from_secs(1));
        assert!(w.look(WORKING, at(t0, 3)).rested.is_none());
        let look = w.look(DONE, at(t0, 40));
        assert!(!look.rested_after_work(), "its rest starts when first seen");
        assert!(w.look(DONE, at(t0, 70)).rested_after_work());
    }

    #[test]
    fn gone_only_after_stable() {
        let t0 = Instant::now();
        let mut w = AgentWatch::new(Work::Stage, t0);
        assert_eq!(w.look(GONE, t0).presence, Presence::Leaving);
        assert_eq!(w.look(GONE, at(t0, 9)).presence, Presence::Leaving);
        assert_eq!(w.look(UNKNOWN, at(t0, 10)).presence, Presence::Here);
        assert_eq!(w.look(GONE, at(t0, 11)).presence, Presence::Leaving);
        assert_eq!(w.look(GONE, at(t0, 21)).presence, Presence::Gone);
        assert!(!w.look(GONE, at(t0, 21)).alive());
        assert!(w.gone(at(t0, 21)) && !w.gone(at(t0, 20)));
    }

    #[test]
    fn a_rest_outlives_a_pane_only_just_gone() {
        let t0 = Instant::now();
        let mut w = AgentWatch::new(Work::Stage, t0);
        w.look(DONE, t0);
        w.look(GONE, at(t0, 5));
        assert_eq!(w.look(DONE, at(t0, 8)).rested, Some(Duration::from_secs(8)));
        assert_eq!(
            w.look(UNKNOWN, at(t0, 9)).rested,
            None,
            "unknown is no rest"
        );
    }

    #[test]
    fn telling_times_its_start_and_rest_anew() {
        let t0 = Instant::now();
        let mut w = AgentWatch::new(Work::Fixes, t0);
        w.look(WORKING, t0);
        w.look(DONE, at(t0, 1));
        w.tell(at(t0, 50));
        let look = w.look(DONE, at(t0, 60));
        assert_eq!(
            (look.since, look.still),
            (Duration::from_secs(10), Duration::from_secs(10))
        );
        assert_eq!(look.rested, Some(Duration::ZERO));
        assert_eq!(look.told, 1);
        assert!(look.worked, "what it did before still counts");
        w.got_on();
        w.touched(at(t0, 70));
        let look = w.look(UNKNOWN, at(t0, 71));
        assert_eq!((look.told, look.still), (0, Duration::from_secs(1)));
    }

    #[test]
    fn held_for_its_prompt_its_start_waits() {
        let t0 = Instant::now();
        let mut w = AgentWatch::new(Work::PlanFixes, t0);
        w.hold(at(t0, 100));
        assert_eq!(w.look(UNKNOWN, at(t0, 101)).since, Duration::from_secs(1));
    }

    #[test]
    fn every_work_has_its_times() {
        for work in [
            Work::Stage,
            Work::Compact,
            Work::PlanFixes,
            Work::Fixes,
            Work::Retro,
        ] {
            assert!(work.starts() > Duration::ZERO, "{work:?}");
            assert!(work.quiet() >= work.starts().min(REST), "{work:?}");
        }
        assert!(Work::Stage.quiet() > Work::Fixes.quiet());
    }
}
