//! Watching: every watched agent and tab of a project, held in one place
//! and looked at kind by kind each tick (ADR 0006). It says what each one
//! calls for (`Call`); the flow does it (`Engine::watching_tick`).
//!
//! What it is told of the panes, the files and the clock comes in a `Sight`:
//! it asks herdr nothing itself, and the tests hand it what they like.

use std::{collections::BTreeMap, path::PathBuf, time::Instant};

use crate::{
    feature::ship::Probe,
    feature::{
        Feature, Stage, Status,
        agents::StageRun,
        artifacts,
        fix_round::{self, Compact, FixPhase, FixRound, Plan},
        watch::{AgentWatch, Look, Presence, STABLE, Seen, Work},
    },
    features::retro::{self, RetroAgent},
    features::stages::{
        agents::{self, Asked, AtRest, File, Stamp, Verdict, Watch, WatchKey, WatchView, stamp},
        fix,
    },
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
    /// What a feature's repositories were last found to be, by slug.
    pub(crate) probe: &'a dyn Fn(&str) -> Option<&'a Probe>,
    /// Whether what machine `id` did on a feature (by slug) came back here
    /// since a time.
    pub(crate) pulled: &'a dyn Fn(&str, &str, Instant) -> bool,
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
    /// A line was typed to it, not seen taken yet.
    pub(crate) told: bool,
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
    /// The Build agents of open fix rounds.
    Fix,
    /// Agents taking on shipping features' conflicts.
    Conflicts,
    /// The tabs of the features' own agents.
    Own,
    /// Retro agents.
    Retro,
    /// Research agents, of features at Discover written here.
    Research,
    /// Tabs of runs no agent watch looks at (a done stage's, one at its gate).
    Idle,
    /// The agent of each open feature's stage at work.
    Stage,
}

/// What a watch calls for, in the order it is to be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Call {
    /// What feature `slug`'s round's agent told to compact came to; `to_fix`:
    /// it makes the fixes next, with no plan.
    Compact {
        slug: String,
        next: Compact,
        to_fix: bool,
    },
    /// What feature `slug`'s round's agent writing its plan came to: the
    /// plan written at `at`, refused when it was at `refused`.
    FixPlan {
        slug: String,
        next: Plan,
        at: Option<Stamp>,
        refused: Option<Stamp>,
    },
    /// What feature `slug`'s round's agent making its fixes came to.
    Fixes { slug: String, fixes: FixesSeen },
    /// Feature `slug`'s round was looked at, its Build run's tab there when
    /// it was (`live`): one whose agent's watch saw it gone, once its calls
    /// are done, forgets its tab.
    FixGone { slug: String, live: bool },
    /// The agent taking on feature `slug`'s conflicts rests with its work
    /// not done: it is told once.
    ConflictsNudge { slug: String },
    /// The agent of feature `slug` waiting for its prompt on `stage` wrote
    /// the stage's file, told by the user in its tab.
    HeldWrote { slug: String, stage: Stage },
    /// The agent of run `n` of `stage` left its tab.
    Exited { slug: String, stage: Stage, n: u32 },
    /// Run `stage` of feature `slug` waits on nothing now: it goes on.
    GoOn { slug: String, stage: Stage },
    /// The code is to be read for run `n` of `stage`, its file at `stamp`.
    CheckCode {
        slug: String,
        stage: Stage,
        n: u32,
        stamp: Stamp,
    },
    /// `stage` is done with a good file: its gate waits.
    Ready { slug: String, stage: Stage },
    /// The Build agent of run `n` rested with `done` of `total` milestones
    /// ticked, and telling it again won't help: the gate waits.
    MilestoneStop {
        slug: String,
        n: u32,
        done: u32,
        total: u32,
    },
    /// It rested there, and is to be told to go on.
    MilestoneGoOn {
        slug: String,
        n: u32,
        done: u32,
        total: u32,
    },
    /// The Build agent of run `n` stopped because the plan doesn't hold: why.
    MilestoneBlocked { slug: String, n: u32, why: String },
    /// `stage`'s agent (of `run`) rested without a good file: told once.
    /// `absent`: there is none; `missing`: what it lacks.
    Nudge {
        slug: String,
        stage: Stage,
        run: Box<StageRun>,
        absent: bool,
        missing: String,
    },
    /// `stage`'s file can't be read and its agent won't be told again: the
    /// user is told what it lacks.
    TellBad {
        slug: String,
        stage: Stage,
        lacks: Vec<String>,
    },
    /// Feature `slug`'s code is to be read again: its build log moved.
    Probe { slug: String },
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

/// What a round's agent making its fixes came to, as its build log says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FixesSeen {
    pub(crate) look: Look,
    /// The round's fixes not ticked yet.
    pub(crate) left: Vec<String>,
    /// Those it changed nothing for, and said why.
    pub(crate) kept: Vec<String>,
    /// Why it stopped, when it says it is blocked.
    pub(crate) blocked: Option<String>,
    /// Its code is to be read now: it rested or is gone, or showed no work
    /// in time.
    pub(crate) probe: bool,
}

/// Every watched agent and tab, of every project.
#[derive(Default)]
pub(crate) struct Watching {
    /// Each stage run's watch, a fix round's on Build's, and the conflicts
    /// agent's on Ship's.
    agents: BTreeMap<WatchKey, Watch>,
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
            Watches::Fix => self.look_fix(sight),
            Watches::Conflicts => self.look_conflicts(sight),
            Watches::Own => self.look_own(sight),
            Watches::Retro => self.look_retro(sight),
            Watches::Research => self.look_research(sight),
            Watches::Idle => self.look_idle(sight),
            Watches::Stage => self.look_stages(sight),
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

    /// The agents taking on shipping features' conflicts, watched like stage
    /// agents: one that rests with its work not done (no plan or questions
    /// written; the merge not committed) is to be told, once.
    fn look_conflicts(&mut self, sight: &Sight) -> Vec<Call> {
        let now = sight.now;
        let mut calls = Vec::new();
        for f in sight.features {
            let Some(r) = (f.shipping.resolving.as_ref()).filter(|r| !r.nudged) else {
                continue;
            };
            let Some(pane) = r.pane.as_deref() else {
                continue;
            };
            // shortcut: only a local tab is nudged, as one on another
            // machine would need its own way in; add it if conflicts run there.
            if crate::machines::work::split_pane(pane).is_some() {
                continue;
            }
            let p = (sight.pane)(pane);
            // Paused: nothing it shows says anything.
            if p.paused {
                continue;
            }
            let found = ((sight.probe)(&f.slug))
                .and_then(|p| p.resolution.as_ref())
                .filter(|found| found.at == r.at && found.planning == r.planning);
            let done = agents::conflicts_done(
                r,
                &(sight.data)(&f.slug),
                found.is_some_and(|f| f.took_in()),
            );
            let file = match done {
                true => File::Good((0, 0)),
                false => File::Absent,
            };
            let key = (sight.project.to_owned(), f.slug.clone(), Stage::Ship);
            let watch = self.entry(key);
            if watch.n != r.n || watch.after != r.at {
                *watch = Watch::for_work(Work::Stage, now);
                (watch.n, watch.after) = (r.n, r.at);
            }
            let Seen { status, alive } = p.seen;
            let asked = Asked::default();
            if matches!(
                agents::judge(watch, status, alive, &file, asked, now),
                Verdict::Nudge { .. }
            ) {
                let slug = f.slug.clone();
                calls.push(Call::ConflictsNudge { slug });
            }
        }
        calls
    }

    /// The Build agents of the open fix rounds, by their round's phase. A
    /// fix round's work starts the agent's watch over (`fix_watch`).
    fn look_fix(&mut self, sight: &Sight) -> Vec<Call> {
        let now = sight.now;
        let mut calls = Vec::new();
        for f in sight.features {
            let Some(round) = f.fix_round.as_ref() else {
                continue;
            };
            let key = (sight.project.to_owned(), f.slug.clone(), Stage::Build);
            let run = f.runs.get(&Stage::Build);
            let pane = (run.and_then(|r| r.pane.as_deref())).map(|p| (sight.pane)(p));
            // Paused, or on a machine out of reach: nothing it shows says anything.
            if pane.is_some_and(|p| p.held()) {
                continue;
            }
            let seen = pane.map_or_else(Seen::default, |p| p.seen);
            // A fresh agent's work starts once its prompt goes: picking its
            // model isn't planning.
            let unsent = run.is_some_and(|r| r.unsent());
            let slug = f.slug.clone();
            match round.phase {
                FixPhase::Ready => {}
                FixPhase::Fixing | FixPhase::Planning if unsent => {
                    let work = match round.phase {
                        FixPhase::Fixing => Work::Fixes,
                        _ => Work::PlanFixes,
                    };
                    self.fix_watch(key, work, now).agent.hold(now);
                }
                FixPhase::Fixing => {
                    let data = (sight.data)(&f.slug);
                    let fixes = self.look_fixes(key, round, &data, seen, pane, now);
                    calls.push(Call::Fixes { slug, fixes });
                }
                // Only a round saved before each round got a fresh agent is
                // told to compact: it goes on from there.
                FixPhase::Compacting | FixPhase::CompactingToFix => {
                    let watch = self.fix_watch(key, Work::Compact, now);
                    calls.push(Call::Compact {
                        slug,
                        next: fix_round::compact_next(watch.agent.look(seen, now)),
                        to_fix: round.phase == FixPhase::CompactingToFix,
                    });
                }
                FixPhase::Planning => {
                    let at = stamp(&fix_round::path(&(sight.data)(&f.slug)));
                    let written = at.is_some_and(|(at, _)| at >= round.asked);
                    let watch = self.fix_watch(key, Work::PlanFixes, now);
                    let look = watch.agent.look(seen, now);
                    calls.push(Call::FixPlan {
                        slug,
                        next: fix_round::plan_next(look, written),
                        at,
                        refused: watch.refused,
                    });
                }
            }
            calls.push(Call::FixGone {
                slug: f.slug.clone(),
                live: run.is_some_and(|r| r.live()),
            });
        }
        calls
    }

    /// The agent making `round`'s fixes, watched at `key`, its build log in
    /// `data`: it touched its log, or got on with its fixes, or was told a
    /// line it hasn't taken yet.
    fn look_fixes(
        &mut self,
        key: WatchKey,
        round: &FixRound,
        data: &std::path::Path,
        seen: Seen,
        pane: Option<Pane>,
        now: Instant,
    ) -> FixesSeen {
        let path = fix::build_log(data);
        let log = match std::fs::read_to_string(&path) {
            Ok(log) => log,
            Err(err) => {
                tracing::warn!("reading {}: {err}", path.display());
                String::new()
            }
        };
        let left = fix_round::left(&log, round.n, &round.items);
        let at = stamp(&path);
        // Its line isn't seen taken yet: it hasn't rested on it.
        let told_now = pane.is_some_and(|p| p.told);
        let watch = self.fix_watch(key, Work::Fixes, now);
        if watch.log != at || told_now {
            watch.log = at;
            watch.agent.touched(now);
        }
        if watch.fixes_left.is_none_or(|was| left.len() < was) {
            watch.fixes_left = Some(left.len());
            watch.agent.got_on();
        }
        let look = watch.agent.look(seen, now);
        // Its code is read once it rests or is gone, or shows no work in
        // time (too quick to see, or it never took the line): Verify's page
        // and its checks due wait on that, not on the patch watch's round.
        let rests = look.worked && (look.resting() || !look.alive());
        let lost = !look.worked && look.since >= Work::Fixes.starts();
        let probe = !watch.probed && (rests || lost);
        watch.probed |= probe;
        FixesSeen {
            look,
            kept: fix_round::kept(&log, round.n, &round.items),
            blocked: crate::feature::artifacts::blocked(&log),
            left,
            probe,
        }
    }

    /// The watch of the Build agent at `key` given `work` by its fix round
    /// at `now`: a fresh one when it had other work.
    pub(crate) fn fix_watch(&mut self, key: WatchKey, work: Work, now: Instant) -> &mut Watch {
        let watch = self.entry(key);
        if watch.agent.work() != work {
            *watch = Watch::for_work(work, now);
        }
        watch
    }

    /// The agent of each open feature's stage at work: its file read and
    /// judged as it rests (`agents::judge`). While a fix round is open, the
    /// round has the Build agent.
    fn look_stages(&mut self, sight: &Sight) -> Vec<Call> {
        let (project, all) = (sight.project, sight.features);
        // Watches of features closed or gone, or of conflicts no longer
        // taken on (Ship runs no agent of its own), have nothing to watch.
        let open = |slug: &str| (all.iter()).find(|f| f.slug == slug && f.status == Status::Open);
        (self.agents).retain(|(p, slug, stage), _| {
            p != project
                || open(slug)
                    .is_some_and(|f| *stage != Stage::Ship || f.shipping.resolving.is_some())
        });
        let mut calls = Vec::new();
        for f in all {
            if let Some((stage, run)) = agents::watched_run(f) {
                self.look_stage(sight, f, stage, run, &mut calls);
            }
        }
        calls
    }

    /// `run` of `stage` of feature `f`: what it calls for goes in `calls`.
    fn look_stage(
        &mut self,
        sight: &Sight,
        f: &Feature,
        stage: Stage,
        run: &StageRun,
        calls: &mut Vec<Call>,
    ) {
        let now = sight.now;
        let slug = || f.slug.clone();
        let key = (sight.project.to_owned(), f.slug.clone(), stage);
        let pane = (run.pane.as_deref()).map(|p| (sight.pane)(p));
        // Out of reach, nothing is known of it: what it wrote may not be here
        // yet, and it is there until a list of its machine's panes says
        // otherwise. Paused, it stopped where it was: nothing it does now
        // says anything.
        if pane.is_some_and(|p| p.held()) {
            return;
        }
        let Seen { status, alive } = pane.map_or_else(Seen::default, |p| p.seen);
        let data = (sight.data)(&f.slug);
        if run.unsent() {
            // No work to judge yet, only a tab to lose, unless the user
            // told it what to do themselves and its file shows it.
            let watch = self.entry(key);
            if agents::held_tab_gone(watch, alive, now) && run.live() {
                calls.push(Call::Forget {
                    slug: slug(),
                    stage,
                });
                return;
            }
            let wrote = artifacts::path(&data, stage)
                .map(|path| agents::read_file(f, stage, &path, run.started));
            // A round's fixes are listed in the build log as this agent
            // starts: that's gerdr's writing, not its.
            let listed =
                stage == Stage::Build && (f.fix_round.as_ref()).is_some_and(|r| !r.before_fixing());
            if alive && !listed && wrote.is_some_and(|file| file.finished().is_some()) {
                calls.push(Call::HeldWrote {
                    slug: slug(),
                    stage,
                });
            }
            return;
        }
        // Its agent left its tab, herdr not just missing it for a moment.
        let left = status.is_none() && alive && agents::exited(run, crate::feature::now());
        let watch = self.entry(key.clone());
        let since = match left {
            true => *watch.left.get_or_insert(now),
            false => {
                watch.left = None;
                now
            }
        };
        if left && now.duration_since(since) >= STABLE {
            calls.push(Call::Exited {
                slug: slug(),
                stage,
                n: run.n,
            });
        }
        let need = crate::feature::agents::run_needs(f, stage);
        let Some(path) = need.and_then(|n| n.artifact).map(|name| data.join(name)) else {
            return;
        };
        let build = stage == Stage::Build;
        let deciding = crate::features::stages::plan_review::deciding(f).map(|r| r.stamp);
        let working = crate::feature::watch::working(status);
        let back = build && run.ready().is_some();
        if back || (build && working && (run.stop().is_some() || run.blocked().is_some())) {
            // Back at Build, or going on past its stop: nothing waits.
            calls.push(Call::GoOn {
                slug: slug(),
                stage,
            });
        }
        // While a fix round is open its watch has the Build agent: the
        // round says when it is over, however its log reads.
        if build && f.fix_round.is_some() {
            return;
        }
        let watch = self.entry(key);
        if watch.n != run.n || watch.agent.work() != Work::Stage {
            // Seen first now: after a restart, a file there already
            // stands for the work done. A build log of any age counts:
            // a fresh Build agent goes on from it.
            *watch = Watch::for_work(Work::Stage, now);
            watch.n = run.n;
            watch.after = if build { 0 } else { run.started };
            if stamp(&path).is_some_and(|s| s.0 >= run.started) {
                watch.agent.set_worked();
            }
        }
        if back {
            // Its code changed after it was done: read it again once
            // the agent rests, whatever it did since.
            watch.agent.set_worked();
        }
        if build && working {
            // What it was told it lacked is its to mend: read anew.
            watch.check.clear();
        }
        let file = agents::read_file(f, stage, &path, watch.after);
        // Build's page ticks them off as they are written.
        let log = stamp(&path);
        let log_moved = build && watch.log != log;
        watch.log = log;
        // The `Blocked:` line is gone, by the agent's hand or the user's.
        let unblocked = run.blocked().is_some() && !matches!(file, File::Blocked(..));
        let asked = Asked {
            // Asked about its suggestions, it may only answer: a chat.
            chat: stage == Stage::Discover || deciding.is_some(),
            nudged: run.nudged(),
        };
        let verdict = agents::judge(watch, status, alive, &file, asked, now);
        // Done on another machine, it is judged on all it did: nothing is
        // decided until what came back started after it was seen done.
        if verdict == Verdict::Wait {
            watch.seen_done = None;
        } else if let Some(id) = run.machine.as_deref() {
            let since = *watch.seen_done.get_or_insert(now);
            if !(sight.pulled)(id, &f.slug, since) {
                return;
            }
        }
        let forget = |calls: &mut Vec<Call>| {
            calls.push(Call::Forget {
                slug: slug(),
                stage,
            });
        };
        match verdict {
            Verdict::Wait => {}
            // Read in already: only a rewrite is news.
            Verdict::Ready(stamp) if deciding.is_some_and(|s| s == Some(stamp)) => {
                if !alive && run.live() {
                    forget(calls);
                }
            }
            Verdict::Ready(stamp)
                if matches!(
                    stage,
                    Stage::Plan | Stage::PlanReview | Stage::Build | Stage::AiReview
                ) =>
            {
                // A refused file is read again now and then: the user may
                // have undone the agent's changes, or committed them.
                if watch.check.due(stamp, now) {
                    watch.check.begin(stamp);
                    calls.push(Call::CheckCode {
                        slug: slug(),
                        stage,
                        n: run.n,
                        stamp,
                    });
                }
            }
            Verdict::Ready(_) => calls.push(Call::Ready {
                slug: slug(),
                stage,
            }),
            Verdict::Stop { done, total } => {
                let long = agents::rested_enough(watch, f.fresh_milestones, status, now);
                let (slug, n) = (slug(), run.n);
                match agents::at_rest(alive, run.stop(), watch.went_on, done, total) {
                    AtRest::Waits => {}
                    AtRest::Gate => calls.push(Call::MilestoneStop {
                        slug,
                        n,
                        done,
                        total,
                    }),
                    AtRest::GoOn if long => calls.push(Call::MilestoneGoOn {
                        slug,
                        n,
                        done,
                        total,
                    }),
                    AtRest::GoOn => {}
                }
                if !alive && run.live() {
                    forget(calls);
                }
            }
            Verdict::Blocked(why) => {
                calls.push(Call::MilestoneBlocked {
                    slug: slug(),
                    n: run.n,
                    why,
                });
                if !alive && run.pane.is_some() {
                    forget(calls);
                }
            }
            Verdict::Nudge { absent } => calls.push(Call::Nudge {
                slug: slug(),
                stage,
                run: Box::new(run.clone()),
                absent,
                missing: watch.missing.join("; "),
            }),
            Verdict::StillBad | Verdict::Gone => {
                if let File::Bad(stamp, lacks) = &file
                    && watch.told_bad != Some(*stamp)
                {
                    watch.told_bad = Some(*stamp);
                    calls.push(Call::TellBad {
                        slug: slug(),
                        stage,
                        lacks: lacks.clone(),
                    });
                }
                if verdict == Verdict::Gone && run.live() {
                    forget(calls);
                }
            }
        }
        if log_moved {
            calls.push(Call::Probe { slug: slug() });
        }
        if unblocked {
            calls.push(Call::GoOn {
                slug: slug(),
                stage,
            });
        }
    }

    /// The watch of `key`, a fresh one if there is none.
    pub(crate) fn entry(&mut self, key: WatchKey) -> &mut Watch {
        self.agents.entry(key).or_default()
    }

    /// The watch of `key`, if there is one.
    pub(crate) fn watch(&self, key: &WatchKey) -> Option<&Watch> {
        self.agents.get(key)
    }

    /// The watch of `key`, to change, if there is one.
    pub(crate) fn watch_mut(&mut self, key: &WatchKey) -> Option<&mut Watch> {
        self.agents.get_mut(key)
    }

    /// Watch `key` as `watch` from here on.
    pub(crate) fn fresh(&mut self, key: WatchKey, watch: Watch) {
        self.agents.insert(key, watch);
    }

    /// Drop the watch of `key`: the next look starts it over.
    pub(crate) fn start_over(&mut self, key: &WatchKey) {
        self.agents.remove(key);
    }

    /// The agent that waited for its prompt on `key` is at work: its watch
    /// starts again, keeping the milestone it goes on from.
    pub(crate) fn watch_its_work(&mut self, key: WatchKey) {
        if let Some(watch) = self.agents.remove(&key).and_then(agents::after_waiting) {
            self.agents.insert(key, watch);
        }
    }

    /// What each watch shows, for the desktops.
    pub(crate) fn views(&self) -> Vec<(WatchKey, WatchView)> {
        (self.agents.iter())
            .map(|(k, w)| (k.clone(), w.view()))
            .collect()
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
    use crate::feature::fix_round::{FixPhase, Plan};
    use crate::feature::{run::Phase, watch::REST};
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
            probe: &|_| None,
            pulled: &|_, _, _| true,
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
        assert_eq!(look(at(AgentStatus::Idle), t0), std::slice::from_ref(&lost));
        // At work again: its time answered starts anew.
        let t1 = t0 + Duration::from_secs(3);
        assert_eq!(
            look(at(AgentStatus::Working), t1),
            std::slice::from_ref(&lost)
        );
        assert_eq!(look(at(AgentStatus::Done), t1), std::slice::from_ref(&lost));
        let answered = Call::ResearchAnswered {
            slug: "a".into(),
            id: 1,
            pane: Some("r1".into()),
        };
        assert_eq!(look(at(AgentStatus::Done), t1 + SETTLE), [lost, answered]);
    }

    #[test]
    fn a_conflicts_agent_resting_with_no_plan_is_nudged_once() {
        let mut f = feature("a", vec![repo("api", true)], 1);
        f.shipping.resolving = Some(crate::feature::Resolving {
            at: 1,
            repos: Vec::new(),
            agent: "claude".into(),
            pane: Some("c1".into()),
            n: 7,
            planning: true,
            nudged: false,
        });
        let fs = [f.clone()];
        let mut w = Watching::default();
        let t0 = Instant::now();
        let mut look = |fs: &[Feature], pane, now| look(&mut w, Watches::Conflicts, fs, pane, now);
        assert!(look(&fs, at(AgentStatus::Working), t0).is_empty());
        let t1 = t0 + Duration::from_secs(1);
        assert!(look(&fs, at(AgentStatus::Idle), t1).is_empty());
        let nudge = Call::ConflictsNudge { slug: "a".into() };
        assert_eq!(look(&fs, at(AgentStatus::Idle), t1 + REST), [nudge]);
        // Nudged, it is left alone; a local tab only, and not one paused.
        f.shipping.resolving.as_mut().unwrap().nudged = true;
        assert!(look(&[f.clone()], at(AgentStatus::Idle), t1 + REST + REST).is_empty());
    }

    /// Feature `a` at Build, its agent in tab `b1`, in a round at `phase`.
    fn in_round(phase: FixPhase, items: &[&str]) -> Feature {
        let mut f = feature("a", vec![repo("api", true)], 3);
        let run = StageRun {
            pane: Some("b1".into()),
            n: 1,
            ..StageRun::default()
        };
        f.runs.insert(Stage::Build, run);
        let mut f = crate::features::fixtures::in_round(f, Stage::Verify, phase);
        let round = f.fix_round.as_mut().unwrap();
        round.items = items.iter().map(|i| (*i).to_owned()).collect();
        round.asked = 0;
        f
    }

    #[test]
    fn a_round_plan_is_read_once_written_and_a_held_agent_is_not_looked_at() {
        let tmp = crate::projects::fixtures::TempDir::new();
        let data = tmp.0.join("a");
        std::fs::create_dir_all(&data).unwrap();
        let f = [in_round(FixPhase::Planning, &[])];
        let mut w = Watching::default();
        let t0 = Instant::now();
        let mut look = |pane, now| look_in(&mut w, Watches::Fix, &f, pane, &tmp.0, now);
        let paused = Pane {
            paused: true,
            ..Pane::default()
        };
        assert!(look(paused, t0).is_empty());
        let plan = |next, at| Call::FixPlan {
            slug: "a".into(),
            next,
            at,
            refused: None,
        };
        let gone = Call::FixGone {
            slug: "a".into(),
            live: true,
        };
        assert_eq!(
            look(at(AgentStatus::Working), t0),
            [plan(Plan::Worked, None), gone.clone()]
        );
        std::fs::write(fix_round::path(&data), "# Fix plan\n").unwrap();
        let at_ = stamp(&fix_round::path(&data));
        assert_eq!(
            look(at(AgentStatus::Idle), t0),
            [plan(Plan::Read, at_), gone]
        );
    }

    #[test]
    fn a_rounds_fixes_say_what_is_left_and_its_code_is_read_once_it_rests() {
        let tmp = crate::projects::fixtures::TempDir::new();
        let data = tmp.0.join("a");
        std::fs::create_dir_all(&data).unwrap();
        let items = ["Fix the login", "Fix the logout"];
        let f = [in_round(FixPhase::Fixing, &items)];
        let round = f[0].fix_round.as_ref().unwrap();
        let log = fix_round::with_items("# Build\n", round.n, &round.items);
        let log = log.replacen("- [ ] Fix the login", "- [x] Fix the login", 1);
        std::fs::write(fix::build_log(&data), log).unwrap();
        let mut w = Watching::default();
        let t0 = Instant::now();
        let mut look = |pane, now| look_in(&mut w, Watches::Fix, &f, pane, &tmp.0, now);
        let fixes = |calls: Vec<Call>| match &calls[..] {
            [Call::Fixes { fixes, .. }, Call::FixGone { .. }] => fixes.clone(),
            other => panic!("{other:?}"),
        };
        let at_work = fixes(look(at(AgentStatus::Working), t0));
        assert_eq!(at_work.left, ["Fix the logout"]);
        assert!(!at_work.probe);
        let resting = fixes(look(at(AgentStatus::Idle), t0 + Duration::from_secs(1)));
        assert!(resting.probe, "read once it rests after work");
        let again = fixes(look(at(AgentStatus::Idle), t0 + Duration::from_secs(2)));
        assert!(!again.probe, "read once");
    }

    /// Feature `a` at Plan, its agent at work in tab `s1`, on machine
    /// `machine` if any.
    fn planning(machine: Option<&str>) -> Feature {
        let mut f = feature("a", vec![repo("api", true)], 1);
        let run = StageRun {
            pane: Some("s1".into()),
            n: 1,
            machine: machine.map(str::to_owned),
            ..StageRun::default()
        };
        f.runs.insert(Stage::Plan, run);
        f
    }

    #[test]
    fn a_stage_agent_resting_with_no_file_is_nudged_once_what_it_did_came_back() {
        let tmp = crate::projects::fixtures::TempDir::new();
        let nudge = |f: &Feature| Call::Nudge {
            slug: "a".into(),
            stage: Stage::Plan,
            run: Box::new(f.runs[&Stage::Plan].clone()),
            absent: true,
            missing: String::new(),
        };
        for (machine, pulled) in [(None, false), (Some("m1"), false), (Some("m1"), true)] {
            let f = [planning(machine)];
            let mut w = Watching::default();
            let t0 = Instant::now();
            let mut look = |pane, now| {
                let sight = Sight {
                    project: "p",
                    features: &f,
                    pane: &|_| pane,
                    data: &|slug| tmp.0.join(slug),
                    probe: &|_| None,
                    pulled: &|_, _, _| pulled,
                    now,
                };
                w.look(Watches::Stage, &sight)
            };
            assert!(look(at(AgentStatus::Working), t0).is_empty());
            let t1 = t0 + Duration::from_secs(1);
            assert!(look(at(AgentStatus::Idle), t1).is_empty());
            let calls = look(at(AgentStatus::Idle), t1 + REST);
            match machine.is_none() || pulled {
                true => assert_eq!(calls, [nudge(&f[0])], "{machine:?}"),
                false => assert!(calls.is_empty(), "nothing came back from it yet"),
            }
        }
    }

    #[test]
    fn a_tab_waiting_for_its_prompt_is_forgotten_once_it_stays_gone() {
        let mut f = planning(None);
        f.runs.get_mut(&Stage::Plan).unwrap().phase = Phase::Prompt;
        let f = [f];
        let mut w = Watching::default();
        let t0 = Instant::now();
        assert!(look(&mut w, Watches::Stage, &f, Pane::default(), t0).is_empty());
        let forget = Call::Forget {
            slug: "a".into(),
            stage: Stage::Plan,
        };
        assert_eq!(
            look(&mut w, Watches::Stage, &f, Pane::default(), t0 + STABLE),
            [forget]
        );
    }

    #[test]
    fn a_closed_features_watch_is_dropped() {
        let mut f = planning(None);
        let mut w = Watching::default();
        let t0 = Instant::now();
        look(
            &mut w,
            Watches::Stage,
            &[f.clone()],
            at(AgentStatus::Working),
            t0,
        );
        assert_eq!(w.views().len(), 1);
        f.status = Status::Done;
        look(&mut w, Watches::Stage, &[f], at(AgentStatus::Working), t0);
        assert!(w.views().is_empty());
    }

    #[test]
    fn a_waiting_watch_keeps_only_where_it_went_on_once_its_agent_works() {
        let mut w = Watching::default();
        let key = ("p".to_owned(), "s".to_owned(), Stage::Build);
        w.watch_its_work(key.clone());
        assert!(w.watch(&key).is_none());
        w.fresh(key.clone(), Watch::of(3));
        w.watch_its_work(key.clone());
        assert!(w.watch(&key).is_none(), "nothing worth keeping");
        let mut waiting = Watch::of(3);
        waiting.went_on = Some(2);
        waiting.agent.set_worked();
        w.fresh(key.clone(), waiting);
        w.watch_its_work(key.clone());
        let watch = w.watch(&key).unwrap();
        assert_eq!(
            (watch.n, watch.went_on, watch.agent.worked()),
            (3, Some(2), false)
        );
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
