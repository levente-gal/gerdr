//! The press plan: what a press of an outcome of a feature's page does, the
//! same on every client. A client says what it sees (`Sees`), and carries
//! the plan out: the desktop with its dialogs, a browser with its sheets.

#[cfg(feature = "desktop")]
mod desktop;

use super::phone_page::{busy_text, checking_text, doc_comments, sandbox_runs};
use super::*;
use crate::features::stages::{agents::PickKind, fix::FixStart, manual_test::ManualChange};
use crate::features::stages::{doc_review::DocFile, manual_test::Outcome as Manual};
use crate::flow::view::View;

/// What a press does (see `press`).
#[derive(Debug, PartialEq)]
pub(crate) enum Press {
    /// Send these commands, in turn, the next only if the one before was done.
    Acts(Vec<crate::flow::Act>),
    /// Ask first: `title`, `body`, and its `go` button, which sends `acts`;
    /// red when it `loses` something (`Then::loses`). `first` is sent before
    /// it asks: a pick stays when the restart it asks about is cancelled.
    Ask {
        title: String,
        body: String,
        go: String,
        loses: bool,
        acts: Vec<crate::flow::Act>,
        first: Vec<crate::flow::Act>,
    },
    /// Ask with the Ship sheet: `title`, `body` (the steps), the squash's
    /// commit `message` to edit when one is among them, and what it asked
    /// (`asked`, the client's to send back with Ship). `first` is sent
    /// before it asks (a tick Push base makes).
    Ship {
        title: String,
        body: String,
        message: Option<String>,
        asked: Asked,
        first: Vec<crate::flow::Act>,
    },
    /// Say this, and do nothing.
    Refused(String),
    /// Read the checks of these pull requests (`pr::ci_reads`) first, off
    /// the client's thread: failing, refused (`pr::ci_refusals`); else `then`.
    CiFirst {
        reads: Vec<(std::path::PathBuf, String, u64)>,
        then: Box<Press>,
    },
    /// The client's own: it shows or opens something, which only a desktop
    /// does.
    Here,
}

/// A press plan: the press, and what a desktop does before and after it
/// (after only once its commands were all done). A browser does the press
/// alone.
#[derive(Debug, PartialEq)]
pub(crate) struct Plan {
    pub press: Press,
    pub before: Vec<HereStep>,
    pub after: Vec<HereStep>,
}

/// What a desktop does around a press's commands, of its own tabs and
/// dialogs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HereStep {
    /// Say what a new pick of `stage`'s agent, model or effort does to
    /// the one open (`View::picked_notice`).
    PickedNotice(Stage),
    /// Forget Code review's diff and close it: its stage started over.
    ForgetCodeReview,
    /// Close Code review's diff, as Esc does: approved.
    CloseCodeReview,
    /// Save the comments of the feature's open diff, for its findings to
    /// go with them, or to be sent themselves: not saved, the press ends.
    SaveReview,
    /// Save the comments of the file shown, to count them.
    SaveDocReview,
    /// Its Ship check is still to come: wait for it, then ask Ship again
    /// (`ask_ship_checked`). The press ends here.
    WaitForProbe,
    /// Check what the sandbox needs here, then ask which of its commands
    /// run (`ask_sandbox_commands`): the desktop's own ask, refusing as the
    /// press does. The press ends here.
    CheckSandboxTools,
    /// Done with `file`: its comments deleted, its review closed.
    DocDone(DocFile),
    /// Close the tabs of `file`.
    CloseDocTabs(DocFile),
    /// Show the Build agent's tab if it waits for its prompt.
    ShowBuildAgent,
    /// Open the feature's workspace, for the tab the commands open: none
    /// opened, the press ends.
    OpenWorkspace,
    /// Note the review card the keyboard goes to after: past finding
    /// `decided`, left to decide; else the one selected.
    NoteCard { decided: Option<String> },
    /// Go to the card noted (`NoteCard`): past the one `decided`, in view.
    SelectCard { decided: bool },
    /// Show what the findings are now in the open diff.
    FindingsChanged,
    /// Criterion `text` was marked: seen, it stays as it is folded; one
    /// that `passes` folds, as what is left to try is what stays open.
    FoldCriterion { text: String, passes: bool },
    /// Say `text`, with an Undo button sending `act`.
    Undo {
        text: String,
        act: Box<crate::flow::Act>,
    },
}

/// What a client sees that the flow daemon's view doesn't say.
pub(crate) trait Sees {
    /// Whether `stage`'s agent is at work in its tab.
    fn live(&self, stage: Stage) -> bool;
    /// Whether a comment on `file` is being written in its open review.
    fn draft_open(&self, file: DocFile) -> bool;
    /// What runs in the feature's workspace, that finishing stops.
    fn running(&self) -> Vec<String>;
    /// What holds up approving Code review, by its diff as the client has
    /// it read (`FeatureOf::gate`): none, nothing does.
    fn review_held(&self) -> Option<String>;
}

/// Why `act` wasn't done, for a command that answers it
/// (`Answers::WhyNot`); none for any other.
pub(crate) fn why_not<'a>(act: &crate::flow::Act, value: &'a serde_json::Value) -> Option<&'a str> {
    (act.answers() == crate::flow::acted::Answers::WhyNot)
        .then(|| value.as_str())
        .flatten()
}

/// Whether what came of `act` stops the commands of a press after it, on
/// every client: not done (`false`, of a command answering whether it was:
/// `Answers::Done`), why not (`why_not`), or a warning or an error said
/// of it.
pub(crate) fn stopped(
    act: &crate::flow::Act,
    value: &serde_json::Value,
    said: &[crate::flow::engine::Effect],
) -> bool {
    use crate::ui::toast::Level;
    let warned = (said.iter().filter_map(|e| e.words()))
        .any(|w| matches!(w.level, Level::Warning | Level::Error));
    let undone = act.answers() == crate::flow::acted::Answers::Done
        && *value == serde_json::Value::Bool(false);
    undone || why_not(act, value).is_some() || warned
}

/// What a browser sees of feature `slug`: its agents as the flow daemon
/// last saw them; no draft open, nothing running it could stop.
pub(crate) struct WebSees<'a> {
    pub view: &'a View,
    pub project: &'a str,
    pub slug: &'a str,
    /// What holds up Code review by the diff the daemon read for this press
    /// (`DiffPage::refusal`).
    pub held: Option<String>,
}

impl Sees for WebSees<'_> {
    fn live(&self, stage: Stage) -> bool {
        (self.view.feature(self.project, self.slug))
            .and_then(|f| f.runs.get(&stage))
            .is_some_and(|r| self.view.stage_run_state(self.project, r).1)
    }

    fn draft_open(&self, _file: DocFile) -> bool {
        false
    }

    fn running(&self) -> Vec<String> {
        Vec::new()
    }

    fn review_held(&self) -> Option<String> {
        self.held.clone()
    }
}

/// What pressing `outcome` on feature `slug`'s page does, `text` written
/// for it if it asks (`PhoneButton::asks`), as a client that `sees` what it
/// does: the press, and what a desktop does around it.
pub(crate) fn press(
    view: &View,
    projects: &crate::projects::Store,
    project: &str,
    slug: &str,
    outcome: &PanelOutcome,
    text: &str,
    sees: &dyn Sees,
) -> Plan {
    let press = decide(view, projects, project, slug, outcome, text, sees);
    let feature = view.feature(project, slug);
    let criteria = view.criteria_of(project, slug);
    let (before, after) = here_steps(outcome, &press, feature, criteria);
    Plan {
        press,
        before,
        after,
    }
}

/// What a desktop does before and after `press` of `outcome` on `feature`.
fn here_steps(
    outcome: &PanelOutcome,
    press: &Press,
    feature: Option<&Feature>,
    criteria: &[crate::feature::manual::Criterion],
) -> (Vec<HereStep>, Vec<HereStep>) {
    // A finding decided moves among the decided: the keyboard goes on to
    // what is left, found before the list changes.
    let decided = |id: &str, decision: &Decision| {
        let open = (feature.and_then(|f| f.review.as_ref()?.finding(id)))
            .is_some_and(|f| f.state == FindingState::Open);
        open && !matches!(decision, Decision::Reopen)
    };
    let dismissed = Decision::Dismiss(String::new());
    let before = match outcome {
        PanelOutcome::DecideFinding(id, _) | PanelOutcome::AskDismiss(id) => {
            let decision = match outcome {
                PanelOutcome::DecideFinding(_, decision) => decision,
                _ => &dismissed,
            };
            let decided = decided(id, decision).then(|| id.clone());
            vec![HereStep::NoteCard { decided }]
        }
        PanelOutcome::DeleteOwnFinding(_) => vec![HereStep::NoteCard { decided: None }],
        // A toast's button can come while the open diff has comments unsaved.
        PanelOutcome::SendFixes
        | PanelOutcome::MakeFindingFixes
        | PanelOutcome::CodeFixes { .. } => vec![HereStep::SaveReview],
        // Its agent's tab opens there.
        PanelOutcome::FixSandbox | PanelOutcome::FixShipProblem(_) => {
            vec![HereStep::OpenWorkspace]
        }
        PanelOutcome::ApproveDoc(_) => vec![HereStep::SaveDocReview],
        PanelOutcome::StartSandbox => vec![HereStep::CheckSandboxTools],
        PanelOutcome::Ship | PanelOutcome::Finish | PanelOutcome::PushBase(_)
            if matches!((press, feature), (Press::Refused(why), Some(f))
                if *why == super::phone_page::checking_text(&f.title)) =>
        {
            vec![HereStep::WaitForProbe]
        }
        _ => Vec::new(),
    };
    let after = match outcome {
        // A pick that restarts nothing says what it does to the one open.
        PanelOutcome::PickAgent(stage, _)
        | PanelOutcome::PickModel(stage)
        | PanelOutcome::PickEffort(stage)
            if matches!(press, Press::Acts(acts) if acts.len() == 1) =>
        {
            vec![HereStep::PickedNotice(*stage)]
        }
        PanelOutcome::StartOver(Stage::CodeReview) => vec![HereStep::ForgetCodeReview],
        PanelOutcome::ApproveCode => vec![HereStep::CloseCodeReview],
        PanelOutcome::ResendFixes => vec![HereStep::ShowBuildAgent],
        // Its comments deleted, its review closed.
        PanelOutcome::ApproveDoc(stage) => vec![HereStep::DocDone(DocFile::Stage(*stage))],
        PanelOutcome::Manual(m @ (Manual::Toggle(i) | Manual::Fail(i, _))) => {
            let Some(c) = criteria.get(*i) else {
                return (before, Vec::new());
            };
            let check = feature.and_then(|f| crate::feature::manual::check(f.manual.as_ref(), c));
            let passed = check.is_some_and(|k| k.state == Verdict::Pass);
            vec![HereStep::FoldCriterion {
                text: c.text.clone(),
                passes: !passed && matches!(m, Manual::Toggle(_)),
            }]
        }
        PanelOutcome::DecideFinding(id, decision) => vec![HereStep::SelectCard {
            decided: decided(id, decision),
        }],
        PanelOutcome::AskDismiss(id) => vec![HereStep::SelectCard {
            decided: decided(id, &dismissed),
        }],
        PanelOutcome::DeleteOwnFinding(_) => vec![
            HereStep::FindingsChanged,
            HereStep::SelectCard { decided: false },
        ],
        // Brought back by its toast's Undo (checklist C4).
        PanelOutcome::DeleteFindingComment(id) => {
            let note = (feature.and_then(|f| f.review.as_ref()?.finding(id)))
                .map(|f| f.note.clone())
                .filter(|note| !note.is_empty());
            let Some(note) = note else {
                return (before, Vec::new());
            };
            let change = crate::features::stages::review::ReviewChange::Note {
                id: id.clone(),
                note,
            };
            vec![HereStep::Undo {
                text: format!("Comment on {id} deleted"),
                act: Box::new(crate::flow::Act::Review { change }),
            }]
        }
        PanelOutcome::SkipCheck {
            repo,
            command,
            skip,
        } => {
            let Some(feature) = feature else {
                return (before, Vec::new());
            };
            let back = crate::features::own_checks::skip_change(feature, repo, command, !skip);
            let text = match skip {
                true => "Skipped for this feature; it applies from the next run",
                false => "No longer skipped; it applies from the next run",
            };
            vec![HereStep::Undo {
                text: text.to_owned(),
                act: Box::new(crate::flow::Act::Record { change: back }),
            }]
        }
        // The plan is done with.
        PanelOutcome::MakeFixes => vec![
            HereStep::DocDone(DocFile::FixPlan),
            HereStep::CloseDocTabs(DocFile::FixPlan),
            HereStep::ShowBuildAgent,
        ],
        _ => Vec::new(),
    };
    (before, after)
}

/// What a web client does for `outcome` pressed on feature `slug`'s
/// page, `text` written for it if it asks (`PhoneButton::asks`): the
/// commands a desktop sends for it, what a desktop's confirm asks first.
fn decide(
    view: &View,
    projects: &crate::projects::Store,
    project: &str,
    slug: &str,
    outcome: &PanelOutcome,
    text: &str,
    sees: &dyn Sees,
) -> Press {
    use crate::{
        features::{
            shipping::{change::ShipChange, run::ShipRun},
            stages::{
                gerdr_sandbox::{SandboxAct, StopFor},
                review::ReviewChange,
            },
        },
        flow::Act,
    };
    let Some(feature) = view.feature(project, slug) else {
        return Press::Refused("gerdr has no such feature".into());
    };
    if let Some(act) = outcome.plain_act() {
        return Press::Acts(vec![act]);
    }
    // Code review goes by its diff, however it is marked done.
    let approve_code = || match sees.review_held() {
        Some(why) => Press::Refused(why),
        None => Press::Acts(vec![Act::ReadAndTick {
            stage: Stage::CodeReview,
        }]),
    };
    let review = |change| Act::Review { change };
    let ship = |run| Act::ShipRun { run: Box::new(run) };
    let findings = feature.review.as_ref();
    let finding = |id: &str| findings.and_then(|r| r.finding(id));
    // Undo of what was done to a finding, on the toast saying it.
    let undo = |act| {
        Some(Box::new(crate::flow::button::Button::Act {
            project: project.to_owned(),
            slug: slug.to_owned(),
            act,
        }))
    };
    // A decision on a finding, then what comes of it, `done` saying which:
    // Undo while others are left to decide, as once none is, its toast
    // offers what comes next instead.
    let decided = |id: &str, decision: Decision, done: String| {
        let id = id.to_owned();
        let was_open = finding(&id).is_some_and(|f| f.state == FindingState::Open);
        let open = findings.map_or(0, |r| r.count(FindingState::Open));
        let reopen = matches!(decision, Decision::Reopen);
        let undo = match was_open && !reopen && open > 1 {
            true => undo(review(ReviewChange::Decide {
                id: id.clone(),
                decision: Decision::Reopen,
            })),
            false => None,
        };
        vec![
            review(ReviewChange::Decide { id, decision }),
            Act::AfterDecision { done, undo },
        ]
    };
    // Whose tab is there, as the flow daemon last saw it.
    let live = |stage: &Stage| sees.live(*stage);
    // A pick, then what it does to the agent open, asked first as a
    // fresh start is.
    let picked = |act: Act| {
        let Some(after) = view.after_pick(projects, project, slug, &act) else {
            return Press::Acts(vec![act]);
        };
        let stage = Stage::AiReview;
        match view.fresh_ask(projects, project, slug, stage, live(&stage)) {
            Some((title, body)) => Press::Ask {
                title,
                body,
                go: "Start fresh".into(),
                loses: false,
                acts: vec![after],
                first: vec![act],
            },
            None => Press::Acts(vec![act, after]),
        }
    };
    let marks = || match crate::features::marks_criteria(feature, Stage::ManualTest) {
        true => None,
        false => {
            let why = match feature.status {
                Status::Open => "hasn't got to Manual test yet",
                _ => "isn't open",
            };
            Some(format!("\u{201c}{}\u{201d} {why}", feature.title))
        }
    };
    let criterion = |i: &usize| view.criteria_of(project, slug).get(*i).cloned();
    let mark = |change| match marks() {
        Some(why) => Press::Refused(why),
        None => Press::Acts(vec![Act::Manual { change }]),
    };
    let acts = match outcome {
        PanelOutcome::ApproveCode => return approve_code(),
        PanelOutcome::Tick => match feature.tick_step() {
            Some(TickStep::ReadAndTick(Stage::CodeReview)) => return approve_code(),
            Some(TickStep::ReadAndTick(stage)) => vec![Act::ReadAndTick { stage }],
            Some(TickStep::Approve(stage)) => vec![Act::Approve { stage }],
            Some(TickStep::Tick) => vec![
                Act::Tick {
                    patch: None,
                    by: "you".into(),
                },
                Act::Probe {
                    prs: false,
                    fetch: false,
                },
            ],
            None => return Press::Refused("Nothing left to mark done".into()),
        },
        PanelOutcome::StartAgent(stage, fresh) => {
            let act = Act::Start {
                stage: *stage,
                fresh: *fresh,
            };
            let asked = (*fresh)
                .then(|| view.fresh_ask(projects, project, slug, *stage, live(stage)))
                .flatten();
            return match asked {
                Some((title, body)) => Press::Ask {
                    title,
                    body,
                    go: "Start fresh".into(),
                    loses: false,
                    acts: vec![act],
                    first: Vec::new(),
                },
                None => Press::Acts(vec![act]),
            };
        }
        // shortcut: the form is the desktop's only, until the web view has one.
        PanelOutcome::AddRepository => {
            return Press::Refused(layout::NO_REPOSITORY.into());
        }
        PanelOutcome::PickAgent(stage, name) => {
            return match view.pick_agent_act(projects, project, slug, *stage, name) {
                Some(act) => picked(act),
                None => Press::Refused(format!("{name} isn't offered there now")),
            };
        }
        PanelOutcome::PickModel(stage) | PanelOutcome::PickEffort(stage) => {
            let kind = match outcome {
                PanelOutcome::PickModel(_) => PickKind::Model,
                _ => PickKind::Effort,
            };
            return match view.stage_pick_act(projects, project, slug, *stage, kind, text) {
                Ok(act) => picked(act),
                Err(why) => Press::Refused(why),
            };
        }
        PanelOutcome::CycleMachine(stage) => {
            if let Some(why) = view.next_place_refusal(projects, feature, *stage) {
                return Press::Refused(why);
            }
            vec![Act::NextPlace { stage: *stage }]
        }
        // Asked first only while it works: what it is doing ends.
        PanelOutcome::StopOnMachine(stage) => {
            let run = feature.runs.get(stage);
            let Some((run, id)) =
                run.and_then(|r| Some((r, r.machine.as_deref().filter(|_| r.pane.is_some())?)))
            else {
                let why = format!("{} has no agent on another machine", stage.label());
                return Press::Refused(why);
            };
            let acts = vec![Act::StopOnMachine { stage: *stage }];
            if !view.run_at_work(project, run) {
                return Press::Acts(acts);
            }
            return Press::Ask {
                title: format!("Stop {}?", run.agent),
                body: format!(
                    "It is working on {}: stopping it there ends what it is doing",
                    view.machine_name(id)
                ),
                go: "Stop agent".into(),
                loses: true,
                acts,
                first: Vec::new(),
            };
        }
        PanelOutcome::RunChecks if view.checks_busy(project, slug) => {
            let text = format!(
                "The checks of \u{201c}{}\u{201d} run already",
                feature.title
            );
            return Press::Refused(text);
        }
        PanelOutcome::RunChecks => vec![Act::RunVerify],
        PanelOutcome::SkipCheck {
            repo,
            command,
            skip,
        } => {
            let change = crate::features::own_checks::skip_change(feature, repo, command, *skip);
            vec![Act::Record { change }]
        }
        PanelOutcome::SendFixes => vec![FixStart::Findings { unplanned: false }.act(None)],
        PanelOutcome::MakeFindingFixes => vec![FixStart::Findings { unplanned: true }.act(None)],
        PanelOutcome::CodeFixes { unplanned } => vec![
            FixStart::CodeReview {
                unplanned: *unplanned,
            }
            .act(None),
        ],
        PanelOutcome::ResendFixes => vec![Act::FixesGo {
            go: crate::features::stages::fix::Go::Again,
            fresh: None,
        }],
        PanelOutcome::FixGroup { fresh } => vec![Act::FixesGo {
            go: crate::features::stages::fix::Go::Next,
            fresh: Some(*fresh),
        }],
        PanelOutcome::HoldFixGroup => vec![Act::HoldFixGroup],
        PanelOutcome::MakeFixes => match view.fixes_refusal(project, slug) {
            Some(why) => return Press::Refused(why),
            None => vec![Act::MakeFixes],
        },
        PanelOutcome::DropFixPlan => {
            let (title, body, go) = crate::features::stages::fix::drop_fix_plan_words(feature);
            return Press::Ask {
                title,
                body,
                go: go.into(),
                loses: true,
                acts: vec![Act::DropFixPlan],
                first: Vec::new(),
            };
        }
        PanelOutcome::NotYet(first) => {
            return Press::Refused(format!("Mark {} done first", first.label()));
        }
        PanelOutcome::ApproveDoc(stage) => {
            if let Some(why) = view.approve_refusal(project, slug, *stage) {
                return Press::Refused(why);
            }
            // Its comments are counted once the one being written is saved.
            if sees.draft_open(DocFile::Stage(*stage)) {
                return Press::Refused(crate::git::worktrees::diff::DRAFT_OPEN.into());
            }
            let acts = vec![Act::Approve { stage: *stage }];
            // Comments not sent are deleted: asked first.
            let count = doc_comments(project, slug, DocFile::Stage(*stage))
                .comments
                .len();
            if count > 0 {
                let name = crate::feature::artifacts::name(*stage).unwrap_or("its file");
                let (title, body) = crate::ui::confirm::approve_unsent_words(name, count);
                let go = "Approve".into();
                return Press::Ask {
                    title,
                    body,
                    go,
                    loses: false,
                    acts,
                    first: Vec::new(),
                };
            }
            acts
        }
        PanelOutcome::StartOver(stage) => {
            return match view.start_over_ask(project, slug, *stage, live(stage)) {
                Ok((title, body)) => Press::Ask {
                    title,
                    body,
                    go: "Start over".into(),
                    loses: true,
                    acts: vec![Act::StartOver { stage: *stage }],
                    first: Vec::new(),
                },
                Err(why) => Press::Refused(why),
            };
        }
        PanelOutcome::RerunResearch(id) => {
            let change =
                crate::features::stages::research_change::ResearchChange::Rerun { id: *id };
            vec![Act::Research { change }]
        }
        PanelOutcome::StopResearch(id) => {
            return Press::Ask {
                title: format!("Stop research R{id}?"),
                body: "Its agent's tab closes, and the question shows as stopped: \
                       Run again researches it anew."
                    .into(),
                go: "Stop".into(),
                loses: true,
                acts: vec![Act::StopResearch { id: *id }],
                first: Vec::new(),
            };
        }
        PanelOutcome::FixSandbox => vec![Act::SandboxRun {
            run: SandboxAct::Fix,
            by_agent: false,
        }],
        PanelOutcome::StartSandbox => {
            let stopping =
                (view.mirror.sandbox_stops).contains(&(project.to_owned(), slug.to_owned()));
            let runs = projects.workflows(feature, |w| w.run.clone());
            let has = crate::features::stages::gerdr_sandbox::has_commands(&runs);
            use crate::features::stages::sandbox_model::{StartRefusal, sandbox_start_refusal};
            return match sandbox_start_refusal(feature, stopping, has) {
                Some(StartRefusal::NoCommands) => Press::Refused(
                    "Say what the sandbox runs: set its commands in the project's settings".into(),
                ),
                Some(why) => Press::Refused(
                    crate::features::stages::gerdr_sandbox::start_refusal_text(why, &feature.title),
                ),
                None => Press::Ask {
                    title: format!("Start the sandbox of \u{201c}{}\u{201d}?", feature.title),
                    body: sandbox_runs(projects, feature),
                    go: "Start".into(),
                    loses: false,
                    acts: vec![Act::SandboxRun {
                        run: SandboxAct::Start,
                        by_agent: false,
                    }],
                    first: Vec::new(),
                },
            };
        }
        PanelOutcome::RestartSandbox => vec![Act::SandboxRun {
            run: SandboxAct::Stop {
                what: StopFor::Restart,
            },
            by_agent: false,
        }],
        PanelOutcome::StopSandbox | PanelOutcome::ResetSandbox | PanelOutcome::RemoveSandbox => {
            let what = match outcome {
                PanelOutcome::ResetSandbox => StopFor::Reset,
                PanelOutcome::RemoveSandbox => StopFor::Remove,
                _ => StopFor::Stop,
            };
            let act = Act::SandboxRun {
                run: SandboxAct::Stop { what },
                by_agent: false,
            };
            // What is still starting stops at once, as on the desktop.
            let starting =
                (view.mirror.sandbox_stops).contains(&(project.to_owned(), slug.to_owned()));
            if what == StopFor::Stop && starting {
                return Press::Acts(vec![act]);
            }
            let (title, body, go) =
                crate::features::stages::gerdr_sandbox::stop_words(what, &feature.title);
            return Press::Ask {
                title,
                body,
                go: go.into(),
                loses: true,
                acts: vec![act],
                first: Vec::new(),
            };
        }

        // AI review's findings.
        PanelOutcome::DecideFinding(id, decision) => {
            let word = match decision {
                Decision::Fix if feature.posts_review() => "marked to comment on GitHub",
                Decision::Fix => "marked to fix",
                Decision::Dismiss(_) => "dismissed",
                Decision::Reopen => "reopened",
            };
            decided(id, decision.clone(), format!("Finding {id} {word}"))
        }
        PanelOutcome::AskDismiss(id) => {
            let why = Decision::Dismiss(text.to_owned());
            decided(id, why, format!("Finding {id} dismissed"))
        }
        PanelOutcome::FixAllFindings => {
            let marked = findings.map_or(0, |r| r.count(FindingState::Open));
            let word = match feature.posts_review() {
                true => "marked to comment on GitHub",
                false => "marked to fix",
            };
            vec![
                review(ReviewChange::FixAll),
                Act::AfterDecision {
                    done: format!("{} {word}", plural(marked, "finding")),
                    undo: None,
                },
            ]
        }
        PanelOutcome::CommentFinding(id) => vec![review(ReviewChange::Note {
            id: id.clone(),
            note: text.to_owned(),
        })],
        PanelOutcome::DeleteFindingComment(id) => vec![review(ReviewChange::Note {
            id: id.clone(),
            note: String::new(),
        })],
        // Brought back where it was by its toast's Undo (checklist C4).
        PanelOutcome::DeleteOwnFinding(id) => {
            let all = findings.map(|r| &r.findings[..]).unwrap_or_default();
            let at = (all.iter().enumerate()).find(|(_, f)| f.id == *id && f.yours);
            let back = at.map(|(at, f)| ReviewChange::RestoreOwn {
                at,
                finding: Box::new(f.clone()),
            });
            vec![
                review(ReviewChange::DeleteOwn { id: id.clone() }),
                Act::AfterDecision {
                    done: format!("Comment {id} deleted"),
                    undo: back.and_then(|back| undo(review(back))),
                },
            ]
        }
        PanelOutcome::AddComment => match feature.current() {
            Some(Stage::PlanReview) => {
                let change = crate::features::stages::plan_review::PlanChange::Add {
                    text: text.to_owned(),
                };
                vec![Act::PlanReview { change }]
            }
            Some(Stage::ManualTest) => {
                return mark(ManualChange::AddComment {
                    text: text.to_owned(),
                    patch: String::new(),
                });
            }
            // A comment on the change as a whole, the flow daemon's to
            // keep with the others (ADR 0020).
            Some(Stage::CodeReview) => {
                let Some(root) = feature.touched().next().map(|r| r.worktree.clone()) else {
                    return Press::Refused("Nothing was changed yet to comment on".into());
                };
                let comment = crate::git::repos::review::Comment {
                    root,
                    text: text.trim().to_owned(),
                    ..Default::default()
                };
                let change =
                    crate::features::stages::doc_review::DocCommentChange::Insert { comment };
                vec![Act::CodeComment { change }]
            }
            _ => vec![review(ReviewChange::Add {
                text: text.to_owned(),
            })],
        },

        // Plan review's suggestions.
        PanelOutcome::OnSuggestion(id, act) => {
            match view.suggestion_acts(project, slug, id, act.clone(), text) {
                Ok(acts) => acts,
                Err(why) => return Press::Refused(why),
            }
        }
        PanelOutcome::AcceptAllSuggestions => vec![Act::PlanReview {
            change: crate::features::stages::plan_review::PlanChange::AcceptAll,
        }],
        // Asked first when decisions go unused or its agent stops.
        PanelOutcome::SkipPlanReview => {
            let decided = (feature.plan_review.as_ref()).is_some_and(|r| {
                (r.suggestions.iter()).any(|s| s.state != crate::feature::plan_review::State::Open)
            });
            let live = !view.plan_review_panes(project, slug).is_empty();
            let acts = vec![Act::SkipPlanReview];
            if !decided && !live {
                return Press::Acts(acts);
            }
            let mut body = String::from("Build reads the plan as it was approved.");
            if decided {
                body.push_str(" Your decisions stay in the feature's record but aren't used.");
            }
            if live {
                body.push_str(" Its agent stops.");
            }
            return Press::Ask {
                title: "Skip Plan review?".into(),
                body,
                go: "Skip".into(),
                loses: false,
                acts,
                first: Vec::new(),
            };
        }
        // Asked first when its agent is at work: it stops.
        PanelOutcome::ChangeDecisions => {
            let acts = vec![Act::ChangeDecisions];
            if !live(&Stage::PlanReview) {
                return Press::Acts(acts);
            }
            return Press::Ask {
                title: "Change the decisions?".into(),
                body: "The final plan moves to the archive folder and its agent stops.".into(),
                go: "Change decisions".into(),
                loses: false,
                acts,
                first: Vec::new(),
            };
        }

        // Manual test's criteria.
        PanelOutcome::Manual(m) => match m {
            Manual::Toggle(i) | Manual::Fail(i, _) | Manual::Write(i) => {
                let Some(c) = criterion(i) else {
                    return Press::Refused("That criterion changed: try again".into());
                };
                let note = match m {
                    Manual::Fail(_, note) => Some(note.clone()),
                    Manual::Write(_) => Some(text.to_owned()),
                    _ => None,
                };
                return mark(ManualChange::Mark {
                    id: c.id,
                    patch: String::new(),
                    note,
                });
            }
            Manual::Clear(i) => match criterion(i) {
                Some(c) => vec![Act::Manual {
                    change: ManualChange::Clear { id: c.id },
                }],
                None => return Press::Refused("That criterion changed: try again".into()),
            },
            Manual::DeleteComment(i) => match criterion(i).filter(|c| c.comment) {
                Some(c) => vec![Act::Manual {
                    change: ManualChange::DeleteComment { id: c.id },
                }],
                None => return Press::Refused("That comment is gone already".into()),
            },
            Manual::MarkPassed => vec![Act::ManualPassed],
            Manual::SendFailures => vec![FixStart::ManualTest { unplanned: false }.act(None)],
            Manual::MakeFixes => vec![FixStart::ManualTest { unplanned: true }.act(None)],
            Manual::EditComment(i) => match criterion(i).filter(|c| c.comment) {
                Some(c) => {
                    return mark(ManualChange::EditComment {
                        id: c.id,
                        text: text.to_owned(),
                        patch: String::new(),
                    });
                }
                None => return Press::Refused("That issue is gone already".into()),
            },
        },

        // Ship.
        PanelOutcome::Ship | PanelOutcome::Finish => {
            return ship_press(view, projects, feature, Vec::new(), sees);
        }
        PanelOutcome::PushBase(repo) => {
            let ticked = (feature.ship_plan.repos.get(repo))
                .is_some_and(|plan| plan.ticked(ShipStep::PushBase));
            if ticked {
                return ship_press(view, projects, feature, Vec::new(), sees);
            }
            // The sheet shows what Ship does once it is ticked, as the
            // daemon ticks it (`ship_repo_plan`).
            let check = (view.features.last_probe(project, slug)).and_then(|p| p.ship.as_ref());
            let Some(default) = (check.into_iter().flat_map(|c| &c.repos))
                .find(|r| r.key == *repo)
                .map(ship::RepoCheck::plan)
            else {
                return Press::Refused(checking_text(&feature.title));
            };
            let mut ticked = feature.clone();
            let plans = &mut ticked.ship_plan.repos;
            plans
                .entry(repo.clone())
                .or_insert(default)
                .toggle(ShipStep::PushBase);
            let change = ShipChange::Step {
                repo: repo.clone(),
                step: ShipStep::PushBase,
            };
            let tick = Act::Ship {
                change: Box::new(change),
            };
            return ship_press(view, projects, &ticked, vec![tick], sees);
        }
        PanelOutcome::ShipRoute(..) | PanelOutcome::ShipTick(..) | PanelOutcome::ShipAfter(_)
            if view.feature_busy(project, slug) =>
        {
            return Press::Refused(busy_text(&feature.title));
        }
        PanelOutcome::ShipRoute(repo, route) => vec![Act::Ship {
            change: Box::new(ShipChange::Route {
                repo: repo.clone(),
                route: *route,
            }),
        }],
        PanelOutcome::ShipTick(repo, step) => vec![Act::Ship {
            change: Box::new(ShipChange::Step {
                repo: repo.clone(),
                step: *step,
            }),
        }],
        PanelOutcome::ShipAfter(after) => vec![Act::Ship {
            change: Box::new(ShipChange::After { after: *after }),
        }],
        PanelOutcome::Untick(stage) => {
            if !feature.is_done(*stage) {
                return Press::Refused(format!("{} isn't done", stage.label()));
            }
            if let Some(why) = view.stage_lock_warning(project, slug, *stage) {
                return Press::Refused(why);
            }
            let act = Act::Reopen { stage: *stage };
            let then = match stage.next().filter(|next| live(next)) {
                Some(next) => {
                    let (title, body) = crate::features::stages::lock::reopen_words(*stage, next);
                    Press::Ask {
                        title,
                        body,
                        go: "Reopen".into(),
                        loses: false,
                        acts: vec![act],
                        first: Vec::new(),
                    }
                }
                None => Press::Acts(vec![act]),
            };
            // A review reopened reads its pull requests' CI first (ADR 0012).
            return match *stage == Stage::Ship && feature.pull().is_some() {
                true => Press::CiFirst {
                    reads: crate::feature::pr::ci_reads(feature),
                    then: Box::new(then),
                },
                false => then,
            };
        }
        // Asked first, saying what follows.
        PanelOutcome::UpdateAllBases | PanelOutcome::UpdateBase(..) => {
            use crate::features::shipping::update::{behind_clean, update_base_ask};
            let (repos, way) = match outcome {
                PanelOutcome::UpdateBase(repo, way) => (vec![repo.clone()], *way),
                _ => {
                    let probe = view.features.last_probe(project, slug);
                    (behind_clean(probe), crate::feature::UpdateWay::Merge)
                }
            };
            let busy = view.feature_busy(project, slug);
            return match update_base_ask(feature, busy, &repos, way) {
                Err(why) => Press::Refused(why),
                Ok((title, body, go)) => Press::Ask {
                    title,
                    body,
                    go: go.into(),
                    loses: false,
                    acts: vec![ship(ShipRun::UpdateBase { repos, way })],
                    first: Vec::new(),
                },
            };
        }
        PanelOutcome::StopResolving(_) => {
            let acts = vec![ship(ShipRun::StopResolving)];
            let Some(resolving) = feature.shipping.resolving.as_ref() else {
                return Press::Acts(acts);
            };
            let (title, body) =
                crate::features::shipping::conflicts::stop_resolving_words(resolving);
            return Press::Ask {
                title,
                body,
                go: "Stop".into(),
                loses: true,
                acts,
                first: Vec::new(),
            };
        }
        PanelOutcome::FixShipProblem(planning) => {
            vec![FixStart::ShipProblem { planning: *planning }.act(None)]
        }
        // A pull request's review posts, pushes and finishes as the
        // desktop's confirm does, asked the same.
        PanelOutcome::SubmitReview(event) => {
            return match view.submit_ask(projects, project, slug, *event) {
                Err(why) => Press::Refused(why),
                Ok((title, body)) => Press::Ask {
                    title,
                    body,
                    go: "Submit".into(),
                    loses: false,
                    acts: vec![ship(ShipRun::SubmitReview { event: *event })],
                    first: Vec::new(),
                },
            };
        }
        PanelOutcome::FinishReview => {
            // What ending it stops in its workspace, as the client sees it.
            let ending = (view.retro_due(projects, project, slug)).then(|| {
                let running = sees.running();
                super::workspace::capitalized(&super::workspace::ending_text(true, &running))
            });
            return match view.finish_review_ask(project, slug, ending) {
                Err(why) => Press::Refused(why),
                Ok((title, body)) => Press::Ask {
                    title,
                    body,
                    go: "Finish".into(),
                    loses: false,
                    acts: vec![Act::FinishReview],
                    first: Vec::new(),
                },
            };
        }
        // One command alike on every client, above.
        PanelOutcome::AskFixPlan
        | PanelOutcome::AskReviewer
        | PanelOutcome::Continue(..)
        | PanelOutcome::FixCi(..)
        | PanelOutcome::FreshFixes(..)
        | PanelOutcome::FreshMilestones(..)
        | PanelOutcome::MakeVerifyFixes
        | PanelOutcome::PlanFixes
        | PanelOutcome::PullBase(..)
        | PanelOutcome::RerunCheck(..)
        | PanelOutcome::RerunShipCi(..)
        | PanelOutcome::ResolveAllConflicts(..)
        | PanelOutcome::ResolveConflicts(..)
        | PanelOutcome::ResumeAgent(..)
        | PanelOutcome::RunFailed
        | PanelOutcome::SendPrompt(..)
        | PanelOutcome::SetUp
        | PanelOutcome::StopCheck(..)
        | PanelOutcome::StopChecks
        | PanelOutcome::Touch(..)
        | PanelOutcome::UpdatePrHead
        | PanelOutcome::WriteFinalPlan
        | PanelOutcome::WriteSummary => outcome.plain_act().into_iter().collect(),
        // What shows or opens something is the desktop's own (`Phone::Hidden`).
        PanelOutcome::AddContext(..)
        | PanelOutcome::AddToFeature(..)
        | PanelOutcome::CheckShip
        | PanelOutcome::CloseShipped
        | PanelOutcome::CodeReview
        | PanelOutcome::CopyPath
        | PanelOutcome::CycleAgent(..)
        | PanelOutcome::Decisions
        | PanelOutcome::DeleteDiffNote(..)
        | PanelOutcome::DeleteShot(..)
        | PanelOutcome::DraftChanges(..)
        | PanelOutcome::DropContext(..)
        | PanelOutcome::EditCommands(..)
        | PanelOutcome::EditDiffNote(..)
        | PanelOutcome::EditFinding(..)
        | PanelOutcome::EditPulls
        | PanelOutcome::EditSummary
        | PanelOutcome::EditOwnSummary
        | PanelOutcome::Evidence
        | PanelOutcome::FindingRefused(..)
        | PanelOutcome::Findings
        | PanelOutcome::FindingsDoc
        | PanelOutcome::FixHere
        | PanelOutcome::FoldCard(..)
        | PanelOutcome::FoldCriteria(..)
        | PanelOutcome::FoldCriterion(..)
        | PanelOutcome::FoldFixRound(..)
        | PanelOutcome::FoldRound(..)
        | PanelOutcome::GoToCurrent
        | PanelOutcome::HandBack
        | PanelOutcome::InstallSkills
        | PanelOutcome::MakeContext(..)
        | PanelOutcome::ManualTest
        | PanelOutcome::New
        | PanelOutcome::NextSandboxPage
        | PanelOutcome::NoteDiscard
        | PanelOutcome::NoteSave
        | PanelOutcome::Open(..)
        | PanelOutcome::OpenBlocked
        | PanelOutcome::OpenDoc(..)
        | PanelOutcome::OpenPr(..)
        | PanelOutcome::OpenRepos(..)
        | PanelOutcome::OpenResearch(..)
        | PanelOutcome::OpenRoundPlan(..)
        | PanelOutcome::OpenSandbox
        | PanelOutcome::OpenSandboxPage(..)
        | PanelOutcome::OwnChecks
        | PanelOutcome::PlanChanges
        | PanelOutcome::Remove
        | PanelOutcome::RemoveRepo(..)
        | PanelOutcome::ReviewConflictPlan(..)
        | PanelOutcome::ReviewFixPlan
        | PanelOutcome::ReviewInPlan
        | PanelOutcome::ReviewRetro
        | PanelOutcome::ReviewView(..)
        | PanelOutcome::RoundDiff(..)
        | PanelOutcome::SandboxLan
        | PanelOutcome::SandboxLog
        | PanelOutcome::SandboxShell
        | PanelOutcome::SetupLog
        | PanelOutcome::Show(..)
        | PanelOutcome::ShowAgent(..)
        | PanelOutcome::ShowCheck(..)
        | PanelOutcome::ShowDiffNote(..)
        | PanelOutcome::ShowFinding(..)
        | PanelOutcome::ShowOwnAgent(..)
        | PanelOutcome::ShowResearch(..)
        | PanelOutcome::ShowResolvingAgent
        | PanelOutcome::ShowSandbox
        | PanelOutcome::ShowShot(..)
        | PanelOutcome::StartRetro
        | PanelOutcome::Stats
        | PanelOutcome::TakeOver
        | PanelOutcome::UndoAfter(..)
        | PanelOutcome::UndoShip(..) => return Press::Here,
    };
    Press::Acts(acts)
}

/// What a web client's Ship (or Finish, or Push base) on `feature` does,
/// as a desktop's `ask_ship_checked` asks it from the latest Ship check:
/// the Ship sheet with its steps and, for a squash, its commit message to
/// edit; or what finishing asks; or why not. `first` goes before it asks.
pub(super) fn ship_press(
    view: &View,
    projects: &crate::projects::Store,
    feature: &Feature,
    first: Vec<crate::flow::Act>,
    sees: &dyn Sees,
) -> Press {
    use crate::{features::shipping::run::ShipRun, flow::Act};
    let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
    let (title, branch) = (feature.title.as_str(), feature.branch());
    if view.feature_busy(project, slug) {
        return Press::Refused(busy_text(title));
    }
    let ship = |run| Act::ShipRun { run: Box::new(run) };
    let with_first = |act| first.iter().cloned().chain([act]).collect::<Vec<_>>();
    let probe = view.features.last_probe(project, slug);
    let check = probe.and_then(|p| p.ship.as_ref());
    match ship_ask(feature, probe) {
        ShipAsk::Checking => Press::Refused(checking_text(title)),
        // A pull request's review ships its own repositories only: Finish
        // ends it (ADR 0032).
        ShipAsk::Finish(_) | ShipAsk::AllRan if feature.pull().is_some() => Press::Refused(
            format!("Nothing left to ship in \u{201c}{title}\u{201d}'s own repositories"),
        ),
        ShipAsk::Blocked(why) => match pull_first_of(feature, probe) {
            Some((repo, base, said)) => {
                let (question, body) = pull_first_words(&repo, &base, &said);
                Press::Ask {
                    title: question,
                    body,
                    go: "Pull".into(),
                    loses: false,
                    acts: vec![ship(ShipRun::PullBase { repo })],
                    first,
                }
            }
            None => Press::Refused(why),
        },
        ShipAsk::Finish(dirty) => {
            let removing = feature.ship_plan.remove_worktrees
                && check.is_some_and(|c| ship::removable(feature, c));
            let worktrees = (feature.repos.len(), removing);
            let (question, mut body) =
                crate::ui::confirm::finish_question(title, &branch, worktrees, &dirty);
            // What ending stops, when no worktree goes to say it.
            if !removing && view.retro_due(projects, project, slug) {
                let ending = super::workspace::ending_text(true, &sees.running());
                body = format!("{body}\n{}", super::workspace::capitalized(&ending));
            }
            Press::Ask {
                title: question,
                body,
                go: "Finish".into(),
                loses: false,
                acts: vec![ship(ShipRun::Finish { unshipped: true })],
                first,
            }
        }
        ShipAsk::AllRan if feature.status == Status::Done => Press::Refused(format!(
            "Every step ticked of \u{201c}{title}\u{201d} ran already"
        )),
        ShipAsk::AllRan => Press::Acts(with_first(ship(ShipRun::Finish { unshipped: false }))),
        ShipAsk::Ready(asked) => {
            // What stops in its workspace, as the client sees it.
            let running = view
                .retro_due(projects, project, slug)
                .then(|| sees.running());
            let retro_on = projects.retro_setting(feature) != crate::projects::Retro::Off;
            let (steps, squashes) =
                ship_steps(feature, &asked, check, running.as_deref(), retro_on);
            let (question, body) = crate::ui::confirm::ship_question(title, &branch, &steps);
            Press::Ship {
                title: question,
                body,
                message: squashes.then(|| ship::squash_message(feature)),
                asked,
                first,
            }
        }
    }
}
