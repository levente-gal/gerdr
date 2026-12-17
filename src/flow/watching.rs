//! Watching: every watched agent and tab of a project, held in one place
//! and looked at kind by kind each tick (ADR 0006). It says what each one
//! calls for (`Call`); the flow does it (`Engine::watching_tick`).
//!
//! What it is told of the panes, the files and the clock comes in a `Sight`:
//! it asks herdr nothing itself, and the tests hand it what they like.

use std::{collections::BTreeMap, path::PathBuf, time::Instant};

use crate::feature::{
    Feature, Stage,
    watch::{AgentWatch, Presence, Seen, Work},
};

/// What a tick knows of a project: its features, its panes, its files and
/// the time.
pub(crate) struct Sight<'a> {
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
}

/// Every watched agent and tab, of every project.
#[derive(Default)]
pub(crate) struct Watching {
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
            Watches::Idle => self.look_idle(sight),
        }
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
    use crate::feature::{agents::StageRun, run::Phase, watch::STABLE};
    use crate::features::fixtures::{feature, repo};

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
        let sight = Sight {
            features,
            pane: &|_| pane,
            data: &|slug| PathBuf::from("/nowhere").join(slug),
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
