//! Watching: every watched agent and tab of a project, held in one place
//! and looked at kind by kind each tick (ADR 0006). It says what each one
//! calls for (`Call`); the flow does it (`Engine::watching_tick`).
//!
//! What it is told of the panes, the files and the clock comes in a `Sight`:
//! it asks herdr nothing itself, and the tests hand it what they like.

use std::{collections::BTreeMap, path::PathBuf, time::Instant};

use crate::{
    feature::{
        Feature, Stage, Status, artifacts,
        watch::{AgentWatch, Presence, STABLE, Seen, Work},
    },
    features::retro::{self, RetroAgent},
    features::stages::agents::stamp,
};

/// What a tick knows of a project: its features, its panes, its files and
/// the time.
pub(crate) struct Sight<'a> {
    pub(crate) project: &'a str,
    pub(crate) features: &'a [Feature],
    /// What is known of a pane.
    pub(crate) pane: &'a dyn Fn(&str) -> Pane,
    /// A feature's data folder, by slug.
    pub(crate) data: &'a dyn Fn(&str) -> PathBuf,
    pub(crate) now: Instant,
}

/// What is known of a pane now.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pane {
    /// On a machine whose panes aren't known now.
    pub(crate) out_of_reach: bool,
    /// Its agent is paused.
    pub(crate) paused: bool,
    /// Still there, here or as its machine last listed it.
    pub(crate) there: bool,
    /// What herdr says of its agent.
    pub(crate) seen: Seen,
}

impl Pane {
    /// Nothing it shows says anything now: paused, or out of reach.
    pub(crate) fn held(&self) -> bool {
        self.out_of_reach || self.paused
    }
}

/// The kinds of watch, in the order a tick looks at them: each one's calls
/// are done before the next is looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Watches {
    /// The tabs of the features' own agents.
    Own,
    /// Retro agents.
    Retro,
    /// Research agents, of features at Discover written here.
    Research,
    /// Tabs of runs no agent watch looks at (a done stage's, one at its gate).
    Idle,
}

/// What a watch calls for, in the order it is to be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Call {
    /// Run `stage` of feature `slug` forgets its tab: it is gone.
    Forget { slug: String, stage: Stage },
    /// Own agent `n` of feature `slug` forgets its tab: it is gone.
    OwnGone { slug: String, n: u32 },
    /// Retro agent `n` of feature `slug`, in tab `pane`, rested with its
    /// retro written anew (at `at`, Unix seconds): the user is told once.
    RetroWritten {
        slug: String,
        n: u32,
        pane: String,
        at: u64,
    },
    /// Research `id` of feature `slug` is answered: its tab, if still there,
    /// is `pane`.
    ResearchAnswered {
        slug: String,
        id: u32,
        pane: Option<String>,
    },
    /// Research `id` of feature `slug` stopped, for `why`.
    ResearchStopped {
        slug: String,
        id: u32,
        why: &'static str,
    },
}

/// Every watched agent and tab, of every project.
#[derive(Default)]
pub(crate) struct Watching {
    /// Since when each research agent's tab has looked done or gone, by its
    /// pane: what it means is taken only once it stays so.
    research: BTreeMap<String, Instant>,
    /// Each retro agent's watch, by project, slug and `OwnRun::n`.
    retros: BTreeMap<(String, String, u32), RetroWatch>,
    /// The tabs of the features' own agents, by pane, while they are seen
    /// gone: forgotten only once they stay gone.
    own: BTreeMap<String, AgentWatch>,
    /// The tabs of runs no agent watch looks at, by pane, while they are
    /// seen gone: forgotten only once they stay gone.
    idle: BTreeMap<String, AgentWatch>,
}

impl Watching {
    /// Look at the watches of `kind` as `sight` sees them: what they call for.
    pub(crate) fn look(&mut self, kind: Watches, sight: &Sight) -> Vec<Call> {
        match kind {
            Watches::Own => self.look_own(sight),
            Watches::Retro => self.look_retro(sight),
            Watches::Research => self.look_research(sight),
            Watches::Idle => self.look_idle(sight),
        }
    }

    /// How each retro agent of the features stands (`retro::judge`), one
    /// paused or on a machine out of reach staying as it was; one that has
    /// rested with its retro written anew is for the user, once each time.
    fn look_retro(&mut self, sight: &Sight) -> Vec<Call> {
        let project = sight.project;
        let live: Vec<(&str, u32, &str, u64, Option<u64>)> = (sight.features.iter())
            .filter(|f| f.writer.is_none())
            .filter_map(|f| {
                let own = retro::live_retro(f)?;
                Some((
                    f.slug.as_str(),
                    own.n,
                    own.pane.as_deref()?,
                    own.started,
                    own.written,
                ))
            })
            .collect();
        // A retro agent whose tab is gone has nothing to watch.
        (self.retros).retain(|(p, slug, n), _| {
            p != project || live.iter().any(|(s, m, ..)| s == slug && m == n)
        });
        let now = sight.now;
        let mut calls = Vec::new();
        for (slug, n, pane, started, told) in live {
            let p = (sight.pane)(pane);
            if p.held() {
                continue;
            }
            let written = retro::written_at(&(sight.data)(slug)).filter(|at| *at >= started);
            let watch = (self.retros)
                .entry((project.to_owned(), slug.to_owned(), n))
                .or_insert_with(|| RetroWatch {
                    agent: AgentWatch::new(Work::Retro, now),
                    stands: RetroAgent::Writing,
                    written,
                });
            if watch.written != written {
                watch.written = written;
                watch.agent.touched(now);
            }
            let look = watch.agent.look(p.seen, now);
            watch.stands = retro::judge(&look, written.is_some());
            let Some(at) = written.filter(|_| watch.stands == RetroAgent::Written) else {
                continue;
            };
            if told.is_some_and(|told| told >= at) {
                continue;
            }
            calls.push(Call::RetroWritten {
                slug: slug.to_owned(),
                n,
                pane: pane.to_owned(),
                at,
            });
        }
        calls
    }

    /// What the running research agents of the features at Discover came
    /// to: answered or stopped, once it stays so.
    fn look_research(&mut self, sight: &Sight) -> Vec<Call> {
        use crate::features::stages::research::{SETTLE, Seen as Came, seen};
        let now = sight.now;
        let mut calls = Vec::new();
        let features = (sight.features.iter())
            .filter(|f| f.status == Status::Open && f.current() == Some(Stage::Discover))
            // Its agent on another machine writes its questions there.
            .filter(|f| (f.runs.get(&Stage::Discover)).is_some_and(|r| r.machine.is_none()));
        for f in features {
            let slug = || f.slug.clone();
            let data = (sight.data)(&f.slug);
            // One with no tab left to watch (taken over from another machine)
            // stops: Run again starts it here.
            for r in (f.research.iter()).filter(|r| r.running() && r.pane.is_none()) {
                calls.push(Call::ResearchStopped {
                    slug: slug(),
                    id: r.id,
                    why: "its tab is gone",
                });
            }
            let running = (f.research.iter())
                .filter(|r| r.running())
                .filter_map(|r| Some((r.id, r.pane.as_ref()?, r.started?)));
            for (id, pane, started) in running {
                let p = (sight.pane)(pane);
                if p.held() {
                    continue;
                }
                let path = artifacts::research_path(&data, id);
                let answered = stamp(&path).is_some_and(|(at, _)| at >= started)
                    && std::fs::read_to_string(&path)
                        .is_ok_and(|text| artifacts::check_research(&text).is_ok());
                let Seen { status, alive } = p.seen;
                let came = seen(answered, alive, status);
                if came == Came::Going {
                    self.research.remove(pane);
                    continue;
                }
                let since = *self.research.entry(pane.clone()).or_insert(now);
                let settle = match came {
                    Came::Gone => STABLE,
                    _ => SETTLE,
                };
                if now.duration_since(since) < settle {
                    continue;
                }
                self.research.remove(pane);
                calls.push(match came {
                    Came::Answered => Call::ResearchAnswered {
                        slug: slug(),
                        id,
                        pane: alive.then(|| pane.clone()),
                    },
                    _ => Call::ResearchStopped {
                        slug: slug(),
                        id,
                        why: "its tab closed",
                    },
                });
            }
        }
        calls
    }

    /// How each retro agent stands, as last looked at, for the desktops.
    pub(crate) fn retro_stands(&self) -> Vec<((String, String, u32), RetroAgent)> {
        (self.retros.iter())
            .map(|(k, w)| (k.clone(), w.stands))
            .collect()
    }

    /// The tabs of the features' own agents that stay gone: their records
    /// forget them, and their pages stop showing them.
    fn look_own(&mut self, sight: &Sight) -> Vec<Call> {
        let now = sight.now;
        let mut calls = Vec::new();
        for f in sight.features {
            for (n, pane) in (f.own_agents.iter()).filter_map(|a| Some((a.n, a.pane.as_ref()?))) {
                let p = (sight.pane)(pane);
                // Paused, or on a machine out of reach: not gone.
                if p.held() || p.seen.alive {
                    self.own.remove(pane);
                    continue;
                }
                let watch = (self.own.entry(pane.clone()))
                    .or_insert_with(|| AgentWatch::new(Work::Tab, now));
                if gone(watch, false, now) {
                    self.own.remove(pane);
                    let slug = f.slug.clone();
                    calls.push(Call::OwnGone { slug, n });
                }
            }
        }
        calls
    }

    /// The runs the agent watch skips forget their tab once it is gone for
    /// `STABLE`, so the page and the press see it gone alike. One on a
    /// machine out of reach, or paused, is left as it is.
    fn look_idle(&mut self, sight: &Sight) -> Vec<Call> {
        let now = sight.now;
        let mut calls = Vec::new();
        let mut seen = BTreeMap::new();
        for (slug, stage, pane) in crate::features::stages::agents::idle_panes(sight.features) {
            let p = (sight.pane)(&pane);
            if p.held() || p.there {
                continue;
            }
            let mut watch =
                (self.idle.remove(&pane)).unwrap_or_else(|| AgentWatch::new(Work::Tab, now));
            if gone(&mut watch, false, now) {
                calls.push(Call::Forget { slug, stage });
            } else {
                seen.insert(pane, watch);
            }
        }
        self.idle = seen;
        calls
    }
}

/// What is kept of a retro agent while it is watched; not saved.
#[derive(Clone, Debug)]
struct RetroWatch {
    agent: AgentWatch,
    /// How it stood when last looked at.
    stands: RetroAgent,
    /// When its retro was written, as last looked at.
    written: Option<u64>,
}

/// Whether a tab watched only for going is gone at `now`: not there for
/// `STABLE`, as herdr may only be coming back.
fn gone(watch: &mut AgentWatch, alive: bool, now: Instant) -> bool {
    let seen = Seen {
        status: None,
        alive,
    };
    watch.look(seen, now).presence == Presence::Gone
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::feature::{agents::StageRun, run::Phase, watch::REST};
    use crate::features::fixtures::{feature, repo};
    use crate::panes::herdr::AgentStatus;
    use std::path::Path;

    /// Feature `a` with Discover done, its tab `p1`.
    fn done_discover() -> Feature {
        let mut f = feature("a", vec![repo("api", true)], 1);
        let run = StageRun {
            pane: Some("p1".into()),
            phase: Phase::Gate { at: 1 },
            ..StageRun::default()
        };
        f.runs.insert(Stage::Discover, run);
        f
    }

    fn look(
        w: &mut Watching,
        kind: Watches,
        features: &[Feature],
        pane: Pane,
        now: Instant,
    ) -> Vec<Call> {
        look_in(w, kind, features, pane, Path::new("/nowhere"), now)
    }

    /// `look`, with the features' data folders in `data`.
    fn look_in(
        w: &mut Watching,
        kind: Watches,
        features: &[Feature],
        pane: Pane,
        data: &Path,
        now: Instant,
    ) -> Vec<Call> {
        let sight = Sight {
            project: "p",
            features,
            pane: &|_| pane,
            data: &|slug| data.join(slug),
            now,
        };
        w.look(kind, &sight)
    }

    #[test]
    fn an_idle_runs_tab_is_forgotten_once_it_stays_gone() {
        let f = [done_discover()];
        let mut w = Watching::default();
        let t0 = Instant::now();
        let gone = Pane::default();
        assert!(look(&mut w, Watches::Idle, &f, gone, t0).is_empty());
        let back = Pane {
            there: true,
            ..Pane::default()
        };
        // Back before `STABLE`: its time gone starts again.
        assert!(look(&mut w, Watches::Idle, &f, back, t0 + Duration::from_secs(5)).is_empty());
        let t1 = t0 + Duration::from_secs(6);
        assert!(look(&mut w, Watches::Idle, &f, gone, t1).is_empty());
        assert!(
            look(
                &mut w,
                Watches::Idle,
                &f,
                gone,
                t1 + STABLE - Duration::from_secs(1)
            )
            .is_empty()
        );
        let forget = Call::Forget {
            slug: "a".into(),
            stage: Stage::Discover,
        };
        assert_eq!(look(&mut w, Watches::Idle, &f, gone, t1 + STABLE), [forget]);
    }

    /// A pane whose agent herdr says is at `status`.
    fn at(status: AgentStatus) -> Pane {
        Pane {
            there: true,
            seen: Seen {
                status: Some(status),
                alive: true,
            },
            ..Pane::default()
        }
    }

    #[test]
    fn a_retro_written_is_told_once_its_agent_rested() {
        let tmp = crate::projects::fixtures::TempDir::new();
        let mut f = feature("a", vec![repo("api", true)], 1);
        f.own_agents = vec![crate::feature::agents::OwnRun {
            n: 1,
            pane: Some("p9".into()),
            task: Some("retro".into()),
            ..Default::default()
        }];
        let data = tmp.0.join("a");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(retro::FILE), "# Retro\n").unwrap();
        let at_ = retro::written_at(&data).unwrap();
        let mut w = Watching::default();
        let t0 = Instant::now();
        let mut look =
            |f: &[Feature], pane, now| look_in(&mut w, Watches::Retro, f, pane, &tmp.0, now);
        let fs = [f.clone()];
        assert!(look(&fs, at(AgentStatus::Working), t0).is_empty());
        let t1 = t0 + Duration::from_secs(1);
        assert!(look(&fs, at(AgentStatus::Idle), t1).is_empty());
        // Paused, it stays as it was.
        let paused = Pane {
            paused: true,
            ..Pane::default()
        };
        assert!(look(&fs, paused, t1 + REST).is_empty());
        let written = Call::RetroWritten {
            slug: "a".into(),
            n: 1,
            pane: "p9".into(),
            at: at_,
        };
        assert_eq!(look(&fs, at(AgentStatus::Idle), t1 + REST), [written]);
        // Told already: nothing new.
        f.own_agents[0].written = Some(at_);
        let fs = [f];
        assert!(look(&fs, at(AgentStatus::Idle), t1 + REST + REST).is_empty());
        assert_eq!(
            w.retro_stands(),
            [(("p".into(), "a".into(), 1), RetroAgent::Written)]
        );
    }

    #[test]
    fn research_is_taken_in_once_it_stays_answered_and_one_with_no_tab_stops() {
        use crate::feature::agents::ResearchRun;
        use crate::features::stages::research::SETTLE;
        let tmp = crate::projects::fixtures::TempDir::new();
        let mut f = feature("a", vec![repo("api", true)], 1);
        f.marks.clear();
        assert_eq!(f.current(), Some(Stage::Discover));
        f.runs.insert(Stage::Discover, StageRun::default());
        let run = |id, pane: Option<&str>| ResearchRun {
            id,
            pane: pane.map(str::to_owned),
            started: Some(0),
            ..ResearchRun::default()
        };
        f.research = vec![run(1, Some("r1")), run(2, None)];
        let data = tmp.0.join("a");
        std::fs::create_dir_all(&data).unwrap();
        let answer = "# R1\n\n## Answer\n\nYes.\n\n## Sources\n\n- docs\n";
        std::fs::write(artifacts::research_path(&data, 1), answer).unwrap();
        let f = [f];
        let mut w = Watching::default();
        let t0 = Instant::now();
        let mut look = |pane, now| look_in(&mut w, Watches::Research, &f, pane, &tmp.0, now);
        let lost = Call::ResearchStopped {
            slug: "a".into(),
            id: 2,
            why: "its tab is gone",
        };
        assert_eq!(look(at(AgentStatus::Idle), t0), [lost.clone()]);
        // At work again: its time answered starts anew.
        let t1 = t0 + Duration::from_secs(3);
        assert_eq!(look(at(AgentStatus::Working), t1), [lost.clone()]);
        assert_eq!(look(at(AgentStatus::Done), t1), [lost.clone()]);
        let answered = Call::ResearchAnswered {
            slug: "a".into(),
            id: 1,
            pane: Some("r1".into()),
        };
        assert_eq!(look(at(AgentStatus::Done), t1 + SETTLE), [lost, answered]);
    }

    #[test]
    fn an_own_agents_tab_is_forgotten_once_it_stays_gone() {
        let mut f = feature("a", vec![repo("api", true)], 1);
        let own = |n, pane: Option<&str>| crate::feature::agents::OwnRun {
            n,
            pane: pane.map(str::to_owned),
            ..Default::default()
        };
        f.own_agents = vec![own(1, Some("p1")), own(2, None)];
        let f = [f];
        let mut w = Watching::default();
        let t0 = Instant::now();
        assert!(look(&mut w, Watches::Own, &f, Pane::default(), t0).is_empty());
        let alive = Pane {
            seen: Seen {
                status: None,
                alive: true,
            },
            ..Pane::default()
        };
        // Back before `STABLE`, or paused: its time gone starts again.
        assert!(look(&mut w, Watches::Own, &f, alive, t0 + Duration::from_secs(5)).is_empty());
        let t1 = t0 + Duration::from_secs(6);
        assert!(look(&mut w, Watches::Own, &f, Pane::default(), t1).is_empty());
        let paused = Pane {
            paused: true,
            ..Pane::default()
        };
        assert!(look(&mut w, Watches::Own, &f, paused, t1 + STABLE).is_empty());
        let t2 = t1 + STABLE + Duration::from_secs(1);
        assert!(look(&mut w, Watches::Own, &f, Pane::default(), t2).is_empty());
        let gone = Call::OwnGone {
            slug: "a".into(),
            n: 1,
        };
        assert_eq!(
            look(&mut w, Watches::Own, &f, Pane::default(), t2 + STABLE),
            [gone]
        );
    }

    #[test]
    fn an_idle_runs_tab_paused_or_out_of_reach_is_left_as_it_is() {
        let f = [done_discover()];
        let mut w = Watching::default();
        let t0 = Instant::now();
        assert!(look(&mut w, Watches::Idle, &f, Pane::default(), t0).is_empty());
        for held in [
            Pane {
                paused: true,
                ..Pane::default()
            },
            Pane {
                out_of_reach: true,
                ..Pane::default()
            },
        ] {
            assert!(look(&mut w, Watches::Idle, &f, held, t0 + STABLE).is_empty());
        }
        // Held, it was let go of: gone again, it waits `STABLE` anew.
        let t1 = t0 + STABLE + STABLE;
        assert!(look(&mut w, Watches::Idle, &f, Pane::default(), t1).is_empty());
    }
}
