//! What a feature's probe coming back, its code read and its squash merged
//! decide, apart from `Gerdr`: the shell (`gerdr_watch`) runs the outcomes.

use super::*;
use crate::feature::{manual::Criterion, ship::Resolution};

/// What `Gerdr` does with a probe that came back, in order
/// (`Features::probed`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProbeEffect {
    /// A finished feature: its "!" problem of a base goes.
    ClearBaseProblem,
    /// Its repositories sit on these bases now, as they did on `was`.
    BasesRead { was: Bases, sits: Bases },
    /// How the conflicts its agent takes on stand.
    ResolutionRead {
        found: Resolution,
        patch: Option<String>,
    },
    /// The card the keyboard was on is picked again: the diff's comments
    /// may be others now.
    ReselectCard,
    /// The fix rounds' diffs take where the code stands.
    RoundsRead {
        heads: BTreeMap<String, String>,
        at: u64,
    },
    /// Its code is this patch now: the marks that no longer hold go, and
    /// Manual test is to do again if its criteria changed.
    CodeIs(String),
    /// Its squash reads as merged.
    Merged(Option<String>),
    /// At Ship, its summary is written once.
    Summary,
    /// What it read may be from before a change: probe it again.
    ProbeAgain,
    /// Ship waited for this probe: ask it now.
    AskShip,
    /// A finished feature: only if it can still ship more, its squash
    /// merged (`merged`) and the Ship that waited (`ask`).
    ShipsMore {
        merged: bool,
        patch: Option<String>,
        ask: bool,
    },
}

impl Features {
    /// The probe of `key` is back, of a feature still `open` here: it
    /// becomes the last read, keeping what it didn't read this time, and
    /// says what `Gerdr` does next.
    pub(crate) fn probed(
        &mut self,
        key: &(String, String),
        mut probe: Probe,
        open: bool,
        jobs: &mut FeatureJobs,
    ) -> Vec<ProbeEffect> {
        let probed = self.probes.entry(key.clone()).or_default();
        probed.running = false;
        let last = probed.last.as_ref();
        let docs = std::mem::take(&mut probe.docs);
        probe.docs = docs.keeping(last.map(|last| &last.docs));
        // Not read this time: as last read.
        if probe.prs.is_none() {
            probe.prs = last.and_then(|last| last.prs.clone());
        }
        if probe.base_ci.is_none() {
            probe.base_ci = last.and_then(|last| last.base_ci.clone());
        }
        let patch = probe.reading.as_ref().ok().map(|r| r.patch.clone());
        let resolution = (probe.resolution.clone()).map(|found| ProbeEffect::ResolutionRead {
            found,
            patch: patch.clone(),
        });
        let merged = probe.merged;
        let mut effects = Vec::new();
        // A finished feature's read is for its tab only, and what it ships
        // more.
        if !open {
            probed.again = false;
            probed.last = Some(probe);
            let ask = jobs.ship_waits.remove(key);
            effects.push(ProbeEffect::ClearBaseProblem);
            effects.extend(resolution);
            effects.push(ProbeEffect::ReselectCard);
            if merged || ask {
                effects.push(ProbeEffect::ShipsMore { merged, patch, ask });
            }
            return effects;
        }
        let again = std::mem::take(&mut probed.again);
        match &probe.reading {
            Err(why) if probed.logged.as_ref() != Some(why) => {
                let (project, slug) = key;
                tracing::warn!("reading the code of feature {project}/{slug}: {why}");
                probed.logged = Some(why.clone());
            }
            Err(_) => {}
            Ok(_) => probed.logged = None,
        }
        let bases =
            |p: &Probe| (p.reading.as_ref().ok()).map(|r| (r.sits_on.clone(), r.odd_base.clone()));
        let was = (probed.last.as_ref()).and_then(bases).unwrap_or_default();
        let sits = bases(&probe);
        let heads = (probe.reading.as_ref().ok()).map(|r| (r.heads.clone(), r.at));
        probed.last = Some(probe);
        effects.push(ProbeEffect::ReselectCard);
        effects.extend(sits.map(|sits| ProbeEffect::BasesRead { was, sits }));
        // The conflicts resolved, the code is the update's: its marks hold.
        effects.extend(resolution);
        effects.extend(heads.map(|(heads, at)| ProbeEffect::RoundsRead { heads, at }));
        effects.extend(patch.clone().map(ProbeEffect::CodeIs));
        if merged {
            effects.push(ProbeEffect::Merged(patch));
        }
        effects.push(ProbeEffect::Summary);
        if again {
            effects.push(ProbeEffect::ProbeAgain);
        } else if jobs.ship_waits.remove(key) {
            effects.push(ProbeEffect::AskShip);
        }
        effects
    }

    /// A probe of `key` the daemon read came: it is the last read, keeping
    /// what it didn't read this time. The flow acted on it there.
    pub(crate) fn took_probe(&mut self, key: &(String, String), mut probe: Probe) {
        let probed = self.probes.entry(key.clone()).or_default();
        probed.running = false;
        let last = probed.last.as_ref();
        let docs = std::mem::take(&mut probe.docs);
        probe.docs = docs.keeping(last.map(|last| &last.docs));
        if probe.prs.is_none() {
            probe.prs = last.and_then(|last| last.prs.clone());
        }
        if probe.base_ci.is_none() {
            probe.base_ci = last.and_then(|last| last.base_ci.clone());
        }
        probed.last = Some(probe);
    }

    /// The next probe of `key` fetches its bases now, not when next due.
    pub(crate) fn fetch_now(&mut self, key: &(String, String)) {
        self.probes.entry(key.clone()).or_default().fetch_at = None;
    }

    /// Project `project`'s GitHub state came, its features' part `read`
    /// (ADR 0033): their last probes show their pull requests and base CI
    /// as it has them, for what reads them there.
    pub(crate) fn took_github(
        &mut self,
        project: &str,
        read: Option<&BTreeMap<String, crate::github::state::FeatureGithub>>,
    ) {
        for ((p, slug), probed) in &mut self.probes {
            let Some(last) = probed.last.as_mut().filter(|_| p == project) else {
                continue;
            };
            let of = read.and_then(|read| read.get(slug));
            last.prs = of.map(|f| f.prs.clone());
            last.base_ci = of.map(|f| f.base_ci.clone());
        }
    }

    /// Whether the probe of `key` back now reads other comments of its diff
    /// than the last one did.
    pub(crate) fn notes_changed(&self, key: &(String, String), probe: &Probe) -> bool {
        (self.probes.get(key))
            .and_then(|p| p.last.as_ref())
            .is_none_or(|last| last.docs.notes != probe.docs.notes)
    }
}

/// What a feature's code read as `patch` comes to (`Feature::code_read`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeIs {
    /// An agent's merges are under way: a commit in one repository while
    /// another still merges is theirs, and `resolution_read` marks the code
    /// once all are through.
    Merging,
    /// The fixes Manual test asked for landed: their marks hold.
    FixesLanded,
    /// Its marks hold. `saved`: it changed all the same, to be saved.
    Holds { saved: bool },
    /// The marks from `stage` on went. `own`: a round's own fixes changed
    /// it, so nobody is told. `pr`: it has a pull request.
    Changed { stage: Stage, own: bool, pr: bool },
}

/// What a squash merged did (`Feature::squash_merged`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Merged {
    /// Ship was its current stage: now done.
    pub finishing: bool,
    pub title: String,
    /// The bases it merged into to push to origin.
    pub bases: Vec<Repo>,
    /// The bases merged only here, not on origin: the warning's words.
    pub local: Option<String>,
}

impl Feature {
    /// Its code reads as `patch`: the marks that no longer hold go (see
    /// `keep_marks`).
    pub(crate) fn code_read(&mut self, patch: &str, now: u64) -> CodeIs {
        if (self.shipping.resolving.as_ref()).is_some_and(|r| !r.planning) {
            return CodeIs::Merging;
        }
        if self.keep_marks(patch, now) {
            return CodeIs::FixesLanded;
        }
        // The code is read after its round is over: its last commit counted.
        let saved = self.carry.is_some() && self.fix_round.as_ref().map(|r| r.n) != self.carry;
        if saved {
            self.carry = None;
        }
        // A round's own fixes change the code: Build goes again, as it must,
        // but nobody is told the code changed behind their back.
        let own = (self.fix_round.as_ref()).is_some_and(|r| !r.before_fixing());
        match self.invalidate(patch, now) {
            Some(stage) => CodeIs::Changed {
                stage,
                own,
                pr: self.pull().is_some(),
            },
            None => CodeIs::Holds { saved },
        }
    }

    /// Its brief's criteria read as `criteria`: Manual test, passed on its
    /// page, is to do again when one was added or reworded since. One ticked
    /// plainly (no results kept) stays. Returns whether it went.
    pub(crate) fn criteria_read(&mut self, criteria: &[Criterion], now: u64) -> bool {
        let reopen = self.status == Status::Open
            && self.marks.contains_key(&Stage::ManualTest)
            && self.manual.is_some()
            && !criteria.is_empty()
            && !feature::manual::all_passed(self.manual.as_ref(), criteria);
        reopen && self.untick(Stage::ManualTest, now)
    }

    /// Its squash reads as merged (`patch` the code it read): Ship is done,
    /// or, shipped already, logged. None when no squash is going, or a later
    /// one finishes nothing.
    pub(crate) fn squash_merged(&mut self, now: u64, patch: Option<&str>) -> Option<Merged> {
        let at_ship = self.status == Status::Open && self.current() == Some(Stage::Ship);
        let later = self.status == Status::Done;
        if !self.squash_going() || !(at_ship || later) {
            return None;
        }
        // A pull request's review is done once finished (ADR 0032).
        let finishing = at_ship && self.pull().is_none();
        let mut shas = std::mem::take(&mut self.shipping.squash_shas);
        for key in self.shipping.squash_repos.clone() {
            self.ship_ran(feature::ShipDone {
                at: now,
                sha: shas.remove(&key),
                repo: key,
                step: ShipStep::Merge,
                url: None,
                undone: None,
            });
        }
        self.shipping.squash_at = None;
        if finishing {
            self.tick(now, "gerdr", patch);
        } else {
            self.log(now, "Squash merged");
        }
        let title = self.title.clone();
        let bases: Vec<Repo> = (self.shipping.push_base.iter())
            .filter_map(|key| self.repo(key).cloned())
            .collect();
        // Squashed with its push unticked: only here, which "done" hides.
        let local = (self.shipping.squash_repos.iter())
            .filter(|key| !self.shipping.push_base.contains(key))
            .filter_map(|key| Some(format!("{} of {key}", self.repo(key)?.base)))
            .collect::<Vec<String>>();
        let local = (!local.is_empty()).then(|| {
            let text = format!("Only here, not on origin: {}", local.join(", "));
            self.log(now, text.clone());
            format!("\u{201c}{title}\u{201d}: {text}; Push on Ship's page sends it")
        });
        Some(Merged {
            finishing,
            title,
            bases,
            local,
        })
    }
}
