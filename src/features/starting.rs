//! A feature being made (Starting): its workspace and page show at once,
//! listing the steps of the start as they go, and the page turns into the
//! feature's own once its worktrees are made. A file keeps it until then
//! (see `start_files`): a flow daemon killed in the middle of it leaves it
//! cut off, to continue or discard.
//!
//! What this file decides is plain data: the steps, their marks and times,
//! what the page and the sidebar row say, and which buttons it offers.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::Seed;
use crate::flow::Done;
use crate::chrome::{
    ButtonStyle, CardTone, CheckLine, CheckTone, FeatureCard, NodeMark, PageButton, PageSection,
    StagePage,
};
use crate::feature::{Stage, layout};

/// A step of a start, in the order they run. Only those a start runs are
/// listed: a sidebar start reads no issue, and waits for git only when
/// another's command holds a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Step {
    ReadIssue,
    WaitGit,
    Worktrees,
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::ReadIssue => "Read the issue",
            Step::WaitGit => "Wait for git",
            Step::Worktrees => "Make worktrees",
        }
    }
}

/// A step with when it began and ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StepRun {
    pub(crate) step: Step,
    #[serde(with = "at_ms::opt")]
    pub(crate) began: Option<Instant>,
    #[serde(with = "at_ms::opt")]
    pub(crate) ended: Option<Instant>,
}

/// What follows once the worktrees are made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Then {
    /// Kept and set up, as the new feature dialog's are.
    #[default]
    Plain,
    /// Started from a seeded dialog: an issue, a todo, a run's proposal.
    Seeded(Seed),
    /// Made from the approved retro of the feature of that slug.
    Retro(String),
    /// Asked for by a web client: what it is for, the agent for Discover,
    /// and the issue it was started from, kept with the feature.
    Phone {
        idea: String,
        agent: Option<String>,
        #[serde(default)]
        issue: Option<crate::feature::IssueRef>,
    },
}

/// How a web client's start from an issue goes on once the issue is read,
/// with no dialog to ask: the worktrees it makes, and Discover's agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebIssue {
    pub work: Work,
    pub agent: Option<String>,
}

/// Where a new feature's repositories are looked for, as `texts::root_search`
/// gives it: the folders, the names left out, and the bases set.
pub(crate) type Search = (Vec<PathBuf>, Vec<String>, Vec<(String, String)>);

/// The work making its worktrees, run again by Retry: plain data, so the
/// flow daemon runs it whoever asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    /// As the new feature dialog sends it.
    Dialog {
        root: layout::Root,
        touched: Vec<String>,
        links: Vec<layout::LinkSpec>,
    },
    /// Its repositories found by name under `from`, as a phone's or a
    /// retro's start finds them, with linked projects' (`links`).
    Named {
        from: PathBuf,
        search: Search,
        others: Vec<PathBuf>,
        named: Vec<String>,
        links: Vec<NamedLink>,
    },
}

/// A linked project of a `Work::Named`: its id and name, its root, and
/// its repositories found by name as the home project's are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedLink {
    pub(crate) project: String,
    pub(crate) name: String,
    pub(crate) root: PathBuf,
    pub(crate) search: Search,
    pub(crate) others: Vec<PathBuf>,
    pub(crate) named: Vec<String>,
}

impl Work {
    /// Make feature `slug`'s worktrees, off the thread.
    pub(crate) fn run(&self, project: &str, title: &str, slug: &str) -> Done {
        let (root, result) = match self {
            Work::Dialog {
                root,
                touched,
                links,
            } => {
                let result = layout::create_spanning(root, slug, touched, links);
                (root.clone(), result)
            }
            Work::Named {
                from,
                search,
                others,
                named,
                links,
            } => {
                let links = (links.iter()).map(|l| {
                    let (root, touched) =
                        super::phone_page::link_root(&l.root, &l.search, &l.others, &l.named)
                            .map_err(|why| format!("{}: {why}", l.name))?;
                    Ok(layout::LinkSpec {
                        project: l.project.clone(),
                        name: l.name.clone(),
                        root,
                        touched,
                    })
                });
                let links: Result<Vec<_>, String> = links.collect();
                let made = super::phone_page::phone_root(from, search, others, named)
                    .and_then(|(root, touched)| Ok((root, touched, links?)));
                match made {
                    Ok((root, touched, links)) => {
                        let result = layout::create_spanning(&root, slug, &touched, &links);
                        (root, result)
                    }
                    Err(why) => {
                        let root = layout::Root {
                            path: from.clone(),
                            multi: false,
                            repos: Vec::new(),
                            home: None,
                        };
                        (root, Err(why))
                    }
                }
            }
        };
        Done::Created {
            project: project.to_owned(),
            title: title.to_owned(),
            slug: slug.to_owned(),
            root,
            result,
        }
    }
}

/// A feature being made, as the flow daemon has it and sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Starting {
    /// Its title; an issue's key until the issue is read.
    pub(crate) title: String,
    #[serde(with = "at_ms")]
    pub(crate) began: Instant,
    pub(crate) steps: Vec<StepRun>,
    /// The repositories whose worktrees were begun, in order: `true` once
    /// made.
    pub(crate) repos: Vec<(String, bool)>,
    /// What git waits for, while it waits: "waiting for a fetch".
    pub(crate) waiting: Option<String>,
    /// Why the current step failed: Retry and Discard are offered.
    pub(crate) failed: Option<String>,
    /// It was cut off, not failed: it is offered to continue.
    #[serde(default)]
    pub(crate) cut: bool,
    /// Stop was pressed: what runs ends, then all made goes.
    pub(crate) stopping: bool,
    pub(crate) then: Then,
    /// Makes its worktrees; none until the dialog of an issue's start is
    /// sent.
    pub(crate) work: Option<Work>,
    /// The issue taken for it, given back on Stop or Discard.
    pub(crate) claimed: Option<Claimed>,
    /// An issue's start: the issue, read again by Retry while unread.
    pub(crate) issue: Option<crate::inbox::issues::Issue>,
    /// An issue's start: the folder its team's settings are read from.
    pub(crate) from: Option<std::path::PathBuf>,
    /// A web client's start from an issue: how it goes on once read.
    #[serde(default)]
    pub(crate) web: Option<Box<WebIssue>>,
}

/// An issue taken for a start, to give back: where its team's settings are,
/// and how it stood before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Claimed {
    pub(crate) home: std::path::PathBuf,
    pub(crate) issue: crate::inbox::issues::Issue,
    pub(crate) before: crate::inbox::tracker::Before,
}

/// An `Instant` over the wire: the Unix millisecond it was.
mod at_ms {
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    fn unix_ms() -> u64 {
        (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_millis() as u64)
    }

    fn to_ms(at: Instant) -> u64 {
        unix_ms().saturating_sub(at.elapsed().as_millis() as u64)
    }

    fn from_ms(ms: u64) -> Instant {
        let ago = Duration::from_millis(unix_ms().saturating_sub(ms));
        Instant::now().checked_sub(ago).unwrap_or_else(Instant::now)
    }

    pub(super) fn serialize<S: Serializer>(at: &Instant, s: S) -> Result<S::Ok, S::Error> {
        to_ms(*at).serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Instant, D::Error> {
        Ok(from_ms(u64::deserialize(d)?))
    }

    pub(super) mod opt {
        use std::time::Instant;

        use serde::{Deserialize, Deserializer, Serialize, Serializer};

        pub(crate) fn serialize<S: Serializer>(
            at: &Option<Instant>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            at.map(super::to_ms).serialize(s)
        }

        pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
            d: D,
        ) -> Result<Option<Instant>, D::Error> {
            Ok(Option::<u64>::deserialize(d)?.map(super::from_ms))
        }
    }
}

/// What the Starting page's buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    Stop,
    Retry,
    /// Retry, for a start cut off.
    Continue,
    Discard,
}

impl Act {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Act::Stop => "Stop",
            Act::Retry => "Retry",
            Act::Continue => "Continue",
            Act::Discard => "Discard",
        }
    }

    /// Its key, as the footer says it.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Act::Retry | Act::Continue => "Enter",
            Act::Stop | Act::Discard => "Ctrl+Shift+Q",
        }
    }
}

/// "0:41", "12:03".
pub(crate) fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

impl Starting {
    /// What the user is asked before `act`, if it is asked: the title, the
    /// words and the button that goes on. Ending it is; a retry isn't.
    pub(crate) fn asks(&self, act: Act) -> Option<(String, String, &'static str)> {
        let title = &self.title;
        match act {
            Act::Retry | Act::Continue => None,
            Act::Stop => Some((
                format!("Stop making \u{201c}{title}\u{201d}?"),
                "What was made of it so far is taken down again.".into(),
                "Stop",
            )),
            Act::Discard => Some((
                format!("Discard \u{201c}{title}\u{201d}?"),
                match self.claimed.is_some() {
                    true => {
                        "What was made of it is taken down, and the issue taken for it goes back."
                            .into()
                    }
                    false => "What was made of it is taken down.".into(),
                },
                "Discard",
            )),
        }
    }

    /// A start named `title` running `steps`, the first begun `now`.
    pub(crate) fn new(title: String, steps: &[Step], then: Then, now: Instant) -> Self {
        let mut steps: Vec<StepRun> = (steps.iter())
            .map(|&step| StepRun {
                step,
                began: None,
                ended: None,
            })
            .collect();
        if let Some(first) = steps.first_mut() {
            first.began = Some(now);
        }
        Self {
            title,
            began: now,
            steps,
            repos: Vec::new(),
            waiting: None,
            failed: None,
            cut: false,
            stopping: false,
            then,
            work: None,
            claimed: None,
            issue: None,
            from: None,
            web: None,
        }
    }

    /// Whether it waits for the new feature dialog of its issue.
    pub(crate) fn at_dialog(&self) -> bool {
        self.work.is_none()
            && self.failed.is_none()
            && !self.stopping
            && self.current() == Some(Step::Worktrees)
    }

    /// The step running or failed: the first not ended.
    pub(crate) fn current(&self) -> Option<Step> {
        (self.steps.iter())
            .find(|s| s.ended.is_none())
            .map(|s| s.step)
    }

    fn run_mut(&mut self, step: Step) -> Option<&mut StepRun> {
        self.steps.iter_mut().find(|s| s.step == step)
    }

    /// `step` ended `now`, and the next one begins.
    pub(crate) fn end(&mut self, step: Step, now: Instant) {
        let Some(i) = self.steps.iter().position(|s| s.step == step) else {
            return;
        };
        self.steps[i].ended.get_or_insert(now);
        if let Some(next) = self.steps.get_mut(i + 1) {
            next.began.get_or_insert(now);
        }
    }

    /// Git waits for `what` ("" once it goes on): a wait step shows before
    /// the worktrees while it waits.
    pub(crate) fn wait(&mut self, what: String, now: Instant) {
        if what.is_empty() {
            self.waiting = None;
            self.end(Step::WaitGit, now);
            return;
        }
        if self.run_mut(Step::WaitGit).is_none() {
            let at = (self.steps.iter())
                .position(|s| s.step == Step::Worktrees)
                .unwrap_or(self.steps.len());
            // The worktrees wait with it: they begin once it ends.
            if let Some(w) = self.steps.get_mut(at) {
                w.began = None;
            }
            let run = StepRun {
                step: Step::WaitGit,
                began: Some(now),
                ended: None,
            };
            self.steps.insert(at, run);
        }
        self.waiting = Some(what);
    }

    /// The worktree of repository `name` is begun `now`: those before it
    /// are made.
    pub(crate) fn repo(&mut self, name: &str, now: Instant) {
        if self.waiting.is_some() {
            self.wait(String::new(), now);
        }
        if let Some(w) = self.run_mut(Step::Worktrees) {
            w.began.get_or_insert(now);
        }
        for r in &mut self.repos {
            r.1 = true;
        }
        self.repos.push((name.to_owned(), false));
    }

    /// Its worktrees were made `now`.
    pub(crate) fn made(&mut self, now: Instant) {
        for r in &mut self.repos {
            r.1 = true;
        }
        self.waiting = None;
        self.end(Step::WaitGit, now);
        self.end(Step::Worktrees, now);
    }

    /// The current step failed for `why`.
    pub(crate) fn fail(&mut self, why: String) {
        self.failed = Some(why);
        self.waiting = None;
    }

    /// It stopped for `why` with nothing wrong in it: cut off.
    pub(crate) fn cut_off(&mut self, why: &str) {
        self.fail(why.into());
        self.cut = true;
    }

    /// Retry from the failed step, `now`: what failed was taken down again,
    /// so its repositories start over; what was done before stays.
    pub(crate) fn retry(&mut self, now: Instant) {
        self.failed = None;
        self.cut = false;
        self.stopping = false;
        // Cut off at its dialog: its issue is read again to open it.
        if self.work.is_none() && self.issue.is_some() {
            for run in &mut self.steps {
                (run.began, run.ended) = (None, None);
            }
        }
        // Its clock counts this try.
        self.began = now;
        self.waiting = None;
        self.steps
            .retain(|s| s.step != Step::WaitGit || s.ended.is_some());
        if let Some(run) = self.steps.iter_mut().find(|s| s.ended.is_none()) {
            if run.step == Step::Worktrees {
                self.repos.clear();
            }
            run.began = Some(now);
        }
    }

    /// The buttons it offers: Stop while it runs, Retry and Discard once a
    /// step failed, none while it stops.
    pub(crate) fn acts(&self) -> Vec<Act> {
        match (&self.failed, self.stopping) {
            (_, true) => Vec::new(),
            (Some(_), false) if self.cut => vec![Act::Continue, Act::Discard],
            (Some(_), false) => vec![Act::Retry, Act::Discard],
            (None, false) => vec![Act::Stop],
        }
    }

    /// The act Enter or Ctrl+Shift+Q does now.
    pub(crate) fn act_of(&self, retry: bool) -> Option<Act> {
        let acts = self.acts();
        let want = |a: &Act| matches!(a, Act::Retry | Act::Continue) == retry;
        acts.into_iter().find(want)
    }

    /// What a step's row says: its name, a worktrees' repositories with
    /// their marks, and how long it took or has run.
    fn row(&self, run: &StepRun, now: Instant) -> String {
        let mut text = run.step.label().to_owned();
        if run.step == Step::Worktrees && !self.repos.is_empty() {
            let repos: Vec<String> = (self.repos.iter())
                .map(|(name, made)| match made {
                    true => format!("{name} \u{2713}"),
                    false => name.clone(),
                })
                .collect();
            text = format!("{text}: {}", repos.join(", "));
        }
        let took = match (run.began, run.ended) {
            (Some(b), Some(e)) => Some(e.saturating_duration_since(b)),
            (Some(b), None) if self.failed.is_none() => Some(now.saturating_duration_since(b)),
            _ => None,
        };
        match took {
            Some(d) => format!("{text} \u{b7} {}", clock(d)),
            None => text,
        }
    }

    /// How it stands in words, under its steps' bar: what it waits for, why
    /// it failed, or that it stops.
    fn state(&self) -> Option<CheckLine> {
        let line = |text: String, tone| Some(CheckLine { text, tone });
        if self.stopping {
            return line("stopping\u{2026}".into(), CheckTone::Note);
        }
        if let Some(why) = &self.failed {
            if self.cut {
                return line(why.clone(), CheckTone::Failed);
            }
            let step = self.current().map_or("It", Step::label);
            return line(format!("{step} failed: {why}"), CheckTone::Failed);
        }
        let what = self.waiting.as_ref()?;
        line(what.clone(), CheckTone::Note)
    }

    /// Its page: its steps as a list with a bar, how it stands, and its
    /// buttons.
    pub(crate) fn page(&self, now: Instant) -> StagePage {
        let done = self.steps.iter().filter(|s| s.ended.is_some()).count();
        let current = self.steps.iter().position(|s| s.ended.is_none());
        let items = (self.steps.iter())
            .map(|s| (s.ended.is_some(), self.row(s, now)))
            .collect();
        // Only the step at work blinks: not one failed, nor while it stops.
        let running = current
            .filter(|_| self.failed.is_none() && !self.stopping)
            .into_iter()
            .collect();
        let acts = self.acts();
        let buttons: Vec<PageButton> = (acts.iter())
            .map(|a| PageButton {
                label: a.label().into(),
                style: match a {
                    Act::Retry | Act::Continue => ButtonStyle::Primary,
                    _ => ButtonStyle::Plain,
                },
            })
            .collect();
        let primary = (acts.iter()).position(|a| matches!(a, Act::Retry | Act::Continue));
        StagePage {
            title: "Starting".into(),
            about: match (&self.failed, self.stopping) {
                (_, true) => "What was made of it is taken down once its step ends.".into(),
                (Some(_), false) if self.cut => "Continue making it, or discard it.".into(),
                (Some(_), false) => "Retry from the failed step, or discard it.".into(),
                (None, false) => "Its worktrees are being made: its brief follows.".into(),
            },
            status: None,
            sections: vec![PageSection::Milestones {
                label: "Steps".into(),
                state: self.state(),
                done,
                total: self.steps.len(),
                items,
                running,
                buttons: (0..buttons.len()).collect(),
            }],
            buttons,
            primary,
            menu: Vec::new(),
        }
    }

    /// What its tab's header says under its title: "starting · 0:12".
    pub(crate) fn sub(&self, now: Instant) -> String {
        let took = clock(now.saturating_duration_since(self.began));
        match (&self.failed, self.stopping) {
            (_, true) => format!("stopping \u{b7} {took}"),
            (Some(_), false) if self.cut => "cut off".into(),
            (Some(_), false) => "failed to start".into(),
            (None, false) => format!("starting \u{b7} {took}"),
        }
    }

    /// The footer's hints: each button's key and label.
    pub(crate) fn hints(&self) -> Vec<(String, String)> {
        (self.acts().into_iter())
            .map(|a| (a.key().to_owned(), a.label().to_owned()))
            .collect()
    }

    /// Its row's card in the sidebar: every stage still to come, its line
    /// the step at work, blinking while it runs.
    pub(crate) fn card(&self) -> FeatureCard {
        let (line, tone) = match (&self.failed, self.stopping) {
            (_, true) => ("Stopping".to_owned(), CardTone::Working),
            (Some(_), false) if self.cut => ("Cut off".to_owned(), CardTone::Failed),
            (Some(_), false) => ("Failed to start".to_owned(), CardTone::Failed),
            (None, false) => {
                let step = self.current().map_or("Starting", Step::label);
                (format!("Starting \u{b7} {step}"), CardTone::Working)
            }
        };
        FeatureCard {
            marks: Stage::ALL.iter().map(|_| NodeMark::Later).collect(),
            stage: Some(Stage::Discover),
            line,
            tone,
            gate: false,
            repos: self.repos.len(),
        }
    }

    /// What its feature tab shows `now`: the stages still to come on the
    /// rail, its steps for a page, and the keys of its buttons.
    /// What its repositories say until it is made: those being made, or
    /// that none are yet.
    fn repo_note(&self) -> crate::chrome::RepoNote {
        let names: Vec<&str> = self.repos.iter().map(|(name, _)| name.as_str()).collect();
        let text = match (names.is_empty(), self.failed.is_some()) {
            _ if self.cut => "What was half made is taken down first".to_owned(),
            (true, true) => "None: its worktrees weren't made".to_owned(),
            (true, false) => "None yet: its worktrees come next".to_owned(),
            (false, true) => format!("Not made: {}", names.join(", ")),
            (false, false) => format!("Being made: {}", names.join(", ")),
        };
        crate::chrome::RepoNote {
            caption: "Starting".into(),
            text,
            error: false,
        }
    }

    pub(crate) fn view(&self, now: Instant) -> crate::chrome::FeatureTabView {
        let rail = (Stage::ALL.iter())
            .map(|stage| crate::chrome::RailNode {
                label: stage.label().into(),
                line: String::new(),
                mark: NodeMark::Later,
                selected: false,
                agent: None,
            })
            .collect();
        crate::chrome::FeatureTabView {
            title: self.title.clone(),
            sub: self.sub(now),
            which: None,
            remove: "",
            rail,
            back: None,
            repos: Vec::new(),
            repos_error: None,
            repo: 0,
            focus: Default::default(),
            expanded: false,
            more: 0,
            picked: None,
            repo_notes: vec![self.repo_note()],
            page: self.page(now),
            review_page: false,
            review_switch: None,
            test_strip: None,
            review_keys: false,
            activity: Vec::new(),
            running: Vec::new(),
            running_more: 0,
            scroll: [0.0; 3],
            hover: None,
            hints: self.hints(),
            marks: Default::default(),
            searchable: false,
            search: None,
        }
    }

    /// What a browser shows of it: its steps with their marks and times,
    /// how it stands, and its buttons.
    pub(crate) fn web_page(&self, now: Instant) -> StartingPage {
        let current = self.steps.iter().position(|s| s.ended.is_none());
        let steps = (self.steps.iter().enumerate())
            .map(|(i, s)| {
                let mark = match (s.ended.is_some(), Some(i) == current) {
                    (true, _) => StepMark::Done,
                    (false, true) if self.failed.is_some() => StepMark::Failed,
                    (false, true) => StepMark::Running,
                    (false, false) => StepMark::Todo,
                };
                (self.row(s, now), mark)
            })
            .collect();
        StartingPage {
            title: self.title.clone(),
            sub: self.sub(now),
            steps,
            state: self.state().map(|l| l.text),
            failed: self.failed.is_some(),
            acts: self.acts(),
        }
    }
}

/// A feature being made as a browser shows it (`Starting::web_page`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StartingPage {
    pub(crate) title: String,
    pub(crate) sub: String,
    /// Each step's line and how it stands.
    pub(crate) steps: Vec<(String, StepMark)>,
    pub(crate) state: Option<String>,
    pub(crate) failed: bool,
    pub(crate) acts: Vec<Act>,
}

/// How a step of a start stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StepMark {
    Done,
    Running,
    Failed,
    Todo,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    fn names(s: &Starting) -> Vec<Step> {
        s.steps.iter().map(|r| r.step).collect()
    }

    #[test]
    fn only_the_steps_it_runs_show_and_a_wait_shows_only_while_git_waits() {
        let t = Instant::now();
        let mut s = Starting::new("Dark mode".into(), &[Step::Worktrees], Then::Plain, t);
        assert_eq!(names(&s), [Step::Worktrees]);
        s.wait("waiting for a fetch (Creating A)".into(), at(t, 1));
        assert_eq!(names(&s), [Step::WaitGit, Step::Worktrees]);
        assert_eq!(s.current(), Some(Step::WaitGit));
        s.repo("api", at(t, 3));
        assert_eq!(s.current(), Some(Step::Worktrees));
        assert_eq!(s.steps[0].ended, Some(at(t, 3)));
        assert_eq!(s.steps[1].began, Some(at(t, 3)));
        s.repo("web", at(t, 4));
        assert_eq!(s.repos, [("api".into(), true), ("web".into(), false)]);
        s.made(at(t, 6));
        assert_eq!(s.current(), None);
        assert_eq!(s.repos, [("api".into(), true), ("web".into(), true)]);
    }

    #[test]
    fn its_repositories_say_what_is_being_made() {
        let t = Instant::now();
        let mut s = Starting::new("Dark mode".into(), &[Step::Worktrees], Then::Plain, t);
        assert_eq!(s.repo_note().text, "None yet: its worktrees come next");
        s.repo("api", at(t, 1));
        s.repo("web", at(t, 2));
        assert_eq!(s.repo_note().text, "Being made: api, web");
        s.fail("no".into());
        assert_eq!(s.repo_note().text, "Not made: api, web");
    }

    #[test]
    fn an_issue_start_reads_it_first() {
        let t = Instant::now();
        let steps = [Step::ReadIssue, Step::Worktrees];
        let mut s = Starting::new("ENG-142".into(), &steps, Then::Plain, t);
        assert_eq!(s.current(), Some(Step::ReadIssue));
        assert_eq!(s.steps[1].began, None);
        s.end(Step::ReadIssue, at(t, 2));
        assert_eq!(s.current(), Some(Step::Worktrees));
        assert_eq!(s.steps[1].began, Some(at(t, 2)));
    }

    #[test]
    fn its_rows_say_their_marks_and_times_and_only_the_step_at_work_blinks() {
        let t = Instant::now();
        let steps = [Step::ReadIssue, Step::Worktrees];
        let mut s = Starting::new("ENG-142".into(), &steps, Then::Plain, t);
        s.end(Step::ReadIssue, at(t, 2));
        s.repo("api", at(t, 2));
        s.repo("web", at(t, 5));
        let page = s.page(at(t, 9));
        let PageSection::Milestones {
            items,
            running,
            done,
            total,
            state,
            ..
        } = &page.sections[0]
        else {
            panic!("a list of steps");
        };
        assert_eq!(
            items,
            &[
                (true, "Read the issue \u{b7} 0:02".to_owned()),
                (
                    false,
                    "Make worktrees: api \u{2713}, web \u{b7} 0:07".to_owned()
                ),
            ]
        );
        assert_eq!((running.as_slice(), *done, *total), (&[1][..], 1, 2));
        assert_eq!(state, &None);
        assert_eq!(s.sub(at(t, 9)), "starting \u{b7} 0:09");
        assert_eq!(page.buttons.len(), 1);
        assert_eq!(page.buttons[0].label, "Stop");
    }

    #[test]
    fn a_failure_offers_retry_and_discard_and_retry_goes_on_from_the_failed_step() {
        let t = Instant::now();
        let steps = [Step::ReadIssue, Step::Worktrees];
        let mut s = Starting::new("Dark mode".into(), &steps, Then::Plain, t);
        s.end(Step::ReadIssue, at(t, 1));
        s.repo("api", at(t, 1));
        s.fail("api already has a branch feature/dark-mode".into());
        assert_eq!(s.acts(), [Act::Retry, Act::Discard]);
        assert_eq!(s.act_of(true), Some(Act::Retry));
        assert_eq!(s.act_of(false), Some(Act::Discard));
        let page = s.page(at(t, 4));
        assert_eq!(page.primary, Some(0));
        let PageSection::Milestones { running, state, .. } = &page.sections[0] else {
            panic!("a list of steps");
        };
        assert!(running.is_empty());
        let state = state.clone().expect("why it failed");
        assert_eq!(state.tone, CheckTone::Failed);
        assert_eq!(
            state.text,
            "Make worktrees failed: api already has a branch feature/dark-mode"
        );
        s.retry(at(t, 8));
        assert_eq!(s.failed, None);
        assert!(s.repos.is_empty());
        // The issue read before stays read.
        assert!(s.steps[0].ended.is_some());
        assert_eq!(s.steps[1].began, Some(at(t, 8)));
        assert_eq!(s.acts(), [Act::Stop]);
    }

    #[test]
    fn one_cut_off_offers_continue_and_discard_and_says_why() {
        let t = Instant::now();
        let mut s = Starting::new("Dark mode".into(), &[Step::Worktrees], Then::Plain, t);
        s.cut_off("gerdr closed");
        assert_eq!(s.acts(), [Act::Continue, Act::Discard]);
        assert_eq!(s.act_of(true), Some(Act::Continue));
        assert_eq!(s.act_of(false), Some(Act::Discard));
        assert_eq!(s.page(t).primary, Some(0));
        assert_eq!(s.state().map(|l| l.text), Some("gerdr closed".into()));
        assert_eq!(s.card().line, "Cut off");
        s.retry(at(t, 3));
        assert!(!s.cut);
        assert_eq!(s.acts(), [Act::Stop]);
    }

    #[test]
    fn one_cut_off_at_its_dialog_reads_its_issue_again() {
        let t = Instant::now();
        let steps = [Step::ReadIssue, Step::Worktrees];
        let mut s = Starting::new("ENG-142".into(), &steps, Then::Plain, t);
        s.issue = Some(crate::inbox::issues::Issue {
            source: crate::inbox::issues::IssueSource::Linear,
            id: "uuid".into(),
            key: "ENG-142".into(),
            title: "Dark mode".into(),
            url: String::new(),
            state: "open".into(),
            labels: Vec::new(),
            updated: String::new(),
            place: "ENG".into(),
        });
        s.end(Step::ReadIssue, at(t, 1));
        assert!(s.at_dialog());
        s.cut_off("gerdr closed");
        s.retry(at(t, 3));
        assert_eq!(s.current(), Some(Step::ReadIssue));
        assert!(!s.at_dialog());
    }

    #[test]
    fn stopping_offers_nothing_and_says_so() {
        let t = Instant::now();
        let mut s = Starting::new("Dark mode".into(), &[Step::Worktrees], Then::Plain, t);
        assert_eq!(s.act_of(false), Some(Act::Stop));
        assert_eq!(s.act_of(true), None);
        s.stopping = true;
        assert!(s.acts().is_empty());
        assert!(s.hints().is_empty());
        let page = s.page(at(t, 1));
        let PageSection::Milestones { state, running, .. } = &page.sections[0] else {
            panic!("a list of steps");
        };
        assert!(running.is_empty());
        assert_eq!(
            state.as_ref().map(|l| l.text.as_str()),
            Some("stopping\u{2026}")
        );
        assert_eq!(s.card().line, "Stopping");
    }

    #[test]
    fn the_phone_gets_the_same_steps_with_their_marks() {
        let t = Instant::now();
        let steps = [Step::ReadIssue, Step::Worktrees];
        let mut s = Starting::new("ENG-142".into(), &steps, Then::Plain, t);
        s.end(Step::ReadIssue, at(t, 1));
        s.fail("no network".into());
        let page = s.web_page(at(t, 2));
        let marks: Vec<StepMark> = page.steps.iter().map(|(_, m)| *m).collect();
        assert_eq!(marks, [StepMark::Done, StepMark::Failed]);
        assert_eq!(page.acts, [Act::Retry, Act::Discard]);
        assert_eq!(
            page.state.as_deref(),
            Some("Make worktrees failed: no network")
        );
    }
}
