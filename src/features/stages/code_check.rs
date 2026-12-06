//! Code check: once a Plan, Build, AI review or Plan review agent rests
//! with its file written, gerdr reads the feature's code off the thread
//! and takes the file, or refuses it.
//!
//! This module owns the check: when the code is read (`CodeCheck::due`),
//! the hop to the worker thread, dropping a read for a run that moved on,
//! and saying a refusal once per (stamp, why). Each stage gives only its
//! rule (`judge`) and what taking the file does (`take_code`).

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use crate::{
    Gerdr,
    ai_work::SendKind,
    feature::{
        self, Feature, Stage, Status, artifacts,
        patch::{self, Reading},
        review_import::{self, CodeRead},
        store,
    },
    features::{
        Done,
        stages::{agents::Stamp, build, plan_review, review},
    },
};

/// How often a refused file's code is read again: undoing the agent's
/// changes, or committing them, lets the file be taken.
const RECHECK: Duration = Duration::from_secs(10);

/// A stage run's code check: being read, or refused, and since when.
#[derive(Clone, Debug, Default)]
pub(crate) struct CodeCheck {
    /// The code is being read for the file with this stamp.
    checking: Option<Stamp>,
    /// The file with this stamp was refused: the code isn't as it should
    /// be, as the text says ("uncommitted changes in api").
    refused: Option<(Stamp, String)>,
    /// When the code was last read for the refused file.
    refused_at: Option<Instant>,
}

impl CodeCheck {
    /// Whether the code is being read.
    pub(crate) fn checking(&self) -> bool {
        self.checking.is_some()
    }

    /// Why the file was refused, as the panel says it.
    pub(crate) fn refused_why(&self) -> Option<&str> {
        self.refused.as_ref().map(|(_, why)| why.as_str())
    }

    /// Whether the code is to be read for the file at `stamp` now: not
    /// read already, and not refused that file within `RECHECK`.
    pub(crate) fn due(&self, stamp: Stamp, now: Instant) -> bool {
        let refused = self.refused.as_ref().is_some_and(|(s, _)| *s == stamp)
            && self
                .refused_at
                .is_some_and(|at| now.duration_since(at) < RECHECK);
        self.checking.is_none() && !refused
    }

    /// The code is read for the file at `stamp`.
    pub(crate) fn begin(&mut self, stamp: Stamp) {
        self.checking = Some(stamp);
    }

    /// The user asked for the code to be read for the file at `stamp`:
    /// what it finds is said again. False while it is being read already.
    pub(crate) fn ask(&mut self, stamp: Stamp) -> bool {
        if self.checking.is_some() {
            return false;
        }
        self.refused = None;
        self.begin(stamp);
        true
    }

    /// The code was read, at `now`.
    fn landed(&mut self, now: Instant) {
        self.checking = None;
        self.refused_at = Some(now);
    }

    /// Keep `why` as what the file at `stamp` was refused for; whether it
    /// is news (said once until it changes).
    pub(super) fn refuse(&mut self, stamp: Stamp, why: String) -> bool {
        let again = self.refused.as_ref() == Some(&(stamp, why.clone()));
        self.refused = Some((stamp, why));
        !again
    }

    /// Nothing refused: the file was taken, or its agent works on it anew.
    pub(crate) fn clear(&mut self) {
        self.refused = None;
    }
}

/// What a code check read, per stage.
#[derive(Debug)]
pub(crate) enum Read {
    Plan(Reading),
    Build(Reading),
    Review(Box<CodeRead>),
    PlanReview(Box<plan_review::PlanRead>),
}

impl Read {
    fn reading_mut(&mut self) -> &mut Reading {
        match self {
            Self::Plan(reading) | Self::Build(reading) => reading,
            Self::Review(read) => &mut read.reading,
            Self::PlanReview(read) => &mut read.reading,
        }
    }
}

/// Why a stage's file isn't taken.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// For the panel and the log ("the agent changed the code in api").
    pub(crate) why: String,
    /// The toast, said once until `why` changes.
    pub(crate) text: String,
    /// A line for the stage's agent on what it lacks (Build's).
    pub(crate) tell: Option<String>,
    /// The code couldn't be read: said as an error, not a warning.
    error: bool,
}

impl Refusal {
    pub(crate) fn new(why: String, text: String) -> Self {
        Self {
            why,
            text,
            tell: None,
            error: false,
        }
    }

    /// Telling the stage's agent `line`, if any, on what it lacks.
    pub(crate) fn telling(self, line: Option<String>) -> Self {
        Self { tell: line, ..self }
    }
}

/// What the worker reads for a stage, gathered on the UI thread.
enum Reader {
    Plan,
    Build,
    Review(PathBuf),
    PlanReview {
        path: PathBuf,
        plan: Option<PathBuf>,
        repos: Vec<(String, PathBuf)>,
    },
}

impl Reader {
    /// Runs git: off the UI thread (checklist D3).
    fn read(&self, feature: &Feature, n: u32) -> Result<Read, String> {
        Ok(match self {
            Self::Plan => Read::Plan(patch::read(feature)?),
            Self::Build => Read::Build(patch::read(feature)?),
            Self::Review(path) => Read::Review(Box::new(review_import::read_code(feature, path)?)),
            Self::PlanReview { path, plan, repos } => Read::PlanReview(Box::new(
                plan_review::read_plan(feature, path, plan.as_deref(), repos, n)?,
            )),
        })
    }
}

/// The repositories a Plan agent changed: it may only read. Glossary and
/// decision records may be left for Build to commit.
fn plan_changes(reading: &Reading) -> Vec<String> {
    let mut changed: Vec<String> = reading.code_dirty();
    changed.extend(reading.stray.iter().cloned());
    let commits = reading.commits.iter().filter(|(_, n)| **n > 0);
    changed.extend(commits.map(|(repo, _)| repo.clone()));
    changed.sort();
    changed.dedup();
    changed
}

/// Whether the agent of `feature` left the code as its stage asks.
fn judge(feature: &Feature, read: &Read) -> Result<(), Refusal> {
    match read {
        Read::Plan(reading) => {
            let changed = plan_changes(reading);
            if changed.is_empty() {
                return Ok(());
            }
            let repos = changed.join(", ");
            Err(Refusal::new(
                format!("the agent changed the code in {repos}"),
                format!(
                    "The Plan agent changed the code in {repos}; undo its changes for the plan to go up for review, or start a fresh agent"
                ),
            ))
        }
        Read::Build(reading) => build::judge(feature, reading),
        Read::Review(read) => review::judge(read),
        Read::PlanReview(read) => plan_review::judge(feature, read),
    }
}

/// Whether run `n` is still the one at work on `stage` of `feature`.
fn running(feature: &Feature, stage: Stage, n: u32) -> bool {
    feature.status == Status::Open
        && feature.current() == Some(stage)
        && feature.runs.get(&stage).is_some_and(|r| r.n == n)
}

impl Gerdr {
    /// The code of feature `slug` was read for run `n` of its `stage`
    /// agent, whose file had `stamp`: the file is taken if the agent kept
    /// to its stage's rule, else refused, said once until it changes.
    pub(crate) fn code_checked(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        n: u32,
        stamp: Stamp,
        result: Result<Read, String>,
    ) {
        let key = (project.to_owned(), slug.to_owned(), stage);
        let Some(watch) = self.engine.jobs.agents.get_mut(&key).filter(|w| w.n == n) else {
            return;
        };
        watch.check.landed(Instant::now());
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if !running(&feature, stage, n) {
            return;
        }
        let read = match result {
            Ok(read) => read,
            Err(why) => {
                let title = &feature.title;
                let label = stage.label();
                let refusal = Refusal {
                    error: true,
                    ..Refusal::new(
                        format!("couldn't read the code: {why}"),
                        format!(
                            "Couldn't check the {label} agent's code of \u{201c}{title}\u{201d}: {why}"
                        ),
                    )
                };
                return self.refuse_code((project, slug), &feature, stage, stamp, refusal);
            }
        };
        let taken = match judge(&feature, &read) {
            Ok(()) => self.take_code(project, slug, n, stamp, read),
            Err(refusal) => Err(refusal),
        };
        match taken {
            Ok(()) => {
                // Taking it may have ended the watch, or started another run.
                let watch = self.engine.jobs.agents.get_mut(&key).filter(|w| w.n == n);
                if let Some(watch) = watch {
                    watch.check.clear();
                }
            }
            Err(refusal) => self.refuse_code((project, slug), &feature, stage, stamp, refusal),
        }
    }

    /// Take the file `read` was read for: what each stage does with it.
    fn take_code(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        stamp: Stamp,
        read: Read,
    ) -> Result<(), Refusal> {
        match read {
            Read::Plan(_) => self.engine.stage_ready(project, slug, Stage::Plan),
            Read::Build(reading) => self.engine.build_done(project, slug, &reading.patch),
            Read::Review(read) => return self.engine.take_review(project, slug, n, *read),
            Read::PlanReview(read) => {
                // The cards come and go around the one the user is on: it stays theirs.
                let selected = self.selected_review_card();
                let taken = (self.engine).take_plan_review(project, slug, n, stamp, *read);
                self.reselect_review_card(selected);
                return taken;
            }
        }
        Ok(())
    }

    /// Refuse the file at `stamp` of `stage` of `feature`: said, logged and
    /// its agent told once until why changes.
    fn refuse_code(
        &mut self,
        (project, slug): (&str, &str),
        feature: &Feature,
        stage: Stage,
        stamp: Stamp,
        refusal: Refusal,
    ) {
        let key = (project.to_owned(), slug.to_owned(), stage);
        let Some(watch) = self.engine.jobs.agents.get_mut(&key) else {
            return;
        };
        let Refusal {
            why,
            mut text,
            tell,
            error,
        } = refusal;
        if !watch.check.refuse(stamp, why.clone()) {
            return;
        }
        let label = stage.label();
        tracing::warn!("feature {project}/{slug}: {label} not taken: {why}");
        if let Some(line) = tell {
            match self
                .engine
                .tell_build_agent(feature, SendKind::BuildCheck, &line)
            {
                Ok(()) => text.push_str("; told the agent"),
                Err(err) => {
                    tracing::warn!("telling the {label} agent of {project}/{slug}: {err}");
                    text.push_str(&format!("; the agent couldn't be told ({err})"));
                }
            }
        }
        if let Some(f) = self.feature_mut(project, slug) {
            f.log(feature::now(), format!("{label} not taken: {why}"));
            self.save_feature(project, slug);
        }
        if error {
            self.show_error(text);
        } else {
            self.show_warning(text);
        }
    }
}

impl crate::flow::engine::Engine {
    /// Read the code of feature `slug` off the thread for run `n` of its
    /// `stage` agent, whose file has `stamp` (see `code_checked`). The
    /// caller began the check (`CodeCheck::begin` or `ask`).
    pub(crate) fn check_code(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        n: u32,
        stamp: Stamp,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let data = store::dir(None, project, slug);
        let reader = match stage {
            Stage::Plan => Reader::Plan,
            Stage::Build => Reader::Build,
            // AI review's file is `review.json` (`feature::agents::needs`).
            Stage::AiReview => Reader::Review(data.join(review_import::REVIEW)),
            Stage::PlanReview => Reader::PlanReview {
                path: data.join(feature::plan_review::FILE),
                plan: artifacts::path(&data, Stage::Plan),
                repos: plan_review::citable(&feature),
            },
            _ => {
                // No code check: let go of it, or it reads "checking" for good.
                tracing::warn!("no code check for {project}/{slug}'s {}", stage.label());
                let key = (project.to_owned(), slug.to_owned(), stage);
                if let Some(watch) = self.jobs.agents.get_mut(&key) {
                    watch.check.landed(Instant::now());
                }
                return;
            }
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        let there = self.machine_dirt(&project, &slug);
        self.feature_work(None, move |_| Done::Checked {
            result: reader.read(&feature, n).map(|mut read| {
                crate::machines::work::with_dirt(&feature, read.reading_mut(), &there);
                read
            }),
            project,
            slug,
            stage,
            n,
            stamp,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn reading(
        dirty: &[&str],
        memory_only: &[&str],
        stray: &[&str],
        commits: &[(&str, usize)],
    ) -> Reading {
        let list = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect();
        Reading {
            dirty: list(dirty),
            memory_only: list(memory_only),
            stray: list(stray),
            commits: commits
                .iter()
                .map(|(r, n)| ((*r).to_owned(), *n))
                .collect::<BTreeMap<_, _>>(),
            ..Reading::default()
        }
    }

    #[test]
    fn a_plan_agent_may_only_read_and_leave_memory_files() {
        assert!(plan_changes(&reading(&[], &[], &[], &[("api", 0)])).is_empty());
        // Glossary and decision records are Build's to commit.
        assert!(plan_changes(&reading(&["api"], &["api"], &[], &[])).is_empty());
        assert_eq!(
            plan_changes(&reading(
                &["api", "db"],
                &["db"],
                &["web"],
                &[("api", 1), ("ui", 2)]
            )),
            ["api", "ui", "web"]
        );
    }

    #[test]
    fn the_code_is_read_once_at_a_time_and_a_refused_file_now_and_then() {
        let t0 = Instant::now();
        let mut check = CodeCheck::default();
        assert!(check.due((1, 1), t0));
        check.begin((1, 1));
        assert!(check.checking() && !check.due((1, 1), t0));
        check.landed(t0);
        assert!(check.refuse((1, 1), "no commits yet".into()));
        assert_eq!(check.refused_why(), Some("no commits yet"));
        // The same file waits a while; a rewritten one is read at once.
        assert!(!check.due((1, 1), t0 + Duration::from_secs(1)));
        assert!(check.due((2, 1), t0 + Duration::from_secs(1)));
        assert!(check.due((1, 1), t0 + RECHECK));
    }

    #[test]
    fn the_same_refusal_is_said_once() {
        let mut check = CodeCheck::default();
        assert!(check.refuse((1, 1), "no commits yet".into()));
        assert!(!check.refuse((1, 1), "no commits yet".into()));
        assert!(check.refuse((1, 1), "uncommitted changes in api".into()));
        assert!(check.refuse((2, 1), "uncommitted changes in api".into()));
        check.clear();
        assert!(check.refuse((2, 1), "uncommitted changes in api".into()));
    }

    #[test]
    fn asking_says_it_again_unless_read_already() {
        let mut check = CodeCheck::default();
        check.refuse((1, 1), "no commits yet".into());
        assert!(check.ask((1, 1)));
        assert_eq!(check.refused_why(), None);
        assert!(!check.ask((1, 1)));
    }
}
