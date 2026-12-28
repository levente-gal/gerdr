//! What each page outcome's press does, pinned outcome by outcome: a change
//! to one shows here as a changed row.

use super::*;
use crate::feature::{AfterStep, UpdateWay, manual::FoldScope, pr_submit::Event};
use crate::features::stages::{manual_test::Outcome as Manual, review_cards::ItemAct};
use crate::flow::view::View;
use crate::git::repos::review::Comment;
use crate::projects::settings_rows::Place;
use std::path::PathBuf;

/// Every outcome, once, with made-up values.
fn every_outcome() -> Vec<PanelOutcome> {
    use PanelOutcome as O;
    let s = Stage::Build;
    let r = || "api".to_string();
    vec![
        O::Tick,
        O::Ship,
        O::Finish,
        O::ShipRoute(r(), Route::Pr),
        O::ShipTick(r(), ShipStep::Push),
        O::ShipAfter(ShipAfter::Remove),
        O::StartAgent(s, false),
        O::StartAgent(s, true),
        O::AddRepository,
        O::SendPrompt(s),
        O::ShowAgent(s),
        O::ShowOwnAgent(1),
        O::ShowResolvingAgent,
        O::ResumeAgent(s),
        O::OpenDoc(s),
        O::OpenBlocked,
        O::ApproveDoc(Stage::Plan),
        O::Continue(s),
        O::RunChecks,
        O::RunFailed,
        O::RerunCheck(0),
        O::StopCheck(0),
        O::StopChecks,
        O::StartSandbox,
        O::OpenSandbox,
        O::OpenSandboxPage(0),
        O::NextSandboxPage,
        O::SandboxLan,
        O::ShowSandbox,
        O::SandboxShell,
        O::RestartSandbox,
        O::ResetSandbox,
        O::StopSandbox,
        O::RemoveSandbox,
        O::FixSandbox,
        O::SandboxLog,
        O::ShowCheck(0),
        O::SkipCheck {
            repo: r(),
            command: "test".into(),
            skip: true,
        },
        O::SetUp,
        O::SetupLog,
        O::Findings,
        O::FindingsDoc,
        O::SendFixes,
        O::MakeFindingFixes,
        O::FixAllFindings,
        O::PlanFixes,
        O::ReviewFixPlan,
        O::MakeFixes,
        O::ResendFixes,
        O::MakeVerifyFixes,
        O::OpenRoundPlan(1),
        O::PlanChanges,
        O::DraftChanges(s, 1),
        O::RoundDiff(1),
        O::FoldFixRound(1),
        O::AskFixPlan,
        O::DropFixPlan,
        O::EditCommands(Place::Pages),
        O::OwnChecks,
        O::DecideFinding("F1".into(), Decision::Fix),
        O::DecideFinding("F1".into(), Decision::Reopen),
        O::AskDismiss("F1".into()),
        O::EditFinding("F1".into()),
        O::CommentFinding("F1".into()),
        O::DeleteFindingComment("F1".into()),
        O::DeleteOwnFinding("F1".into()),
        O::EditDiffNote(Comment::default()),
        O::DeleteDiffNote(Comment::default()),
        O::ShowDiffNote(Comment::default()),
        O::AddComment,
        O::ShowFinding("F1".into()),
        O::FindingRefused("no"),
        O::FoldRound(1),
        O::ReviewView(crate::chrome::ReviewView::Code),
        O::CodeReview,
        O::ApproveCode,
        O::CodeFixes { unplanned: false },
        O::ManualTest,
        O::Manual(Manual::Toggle(0)),
        O::Manual(Manual::Write(0)),
        O::Manual(Manual::Fail(0, "no".into())),
        O::Manual(Manual::Clear(0)),
        O::Manual(Manual::MarkPassed),
        O::Manual(Manual::SendFailures),
        O::Manual(Manual::MakeFixes),
        O::Manual(Manual::EditComment(0)),
        O::Manual(Manual::DeleteComment(0)),
        O::FoldCriterion(0, true),
        O::ShowShot(0, 0),
        O::DeleteShot(0, 0),
        O::FoldCard(0, true),
        O::FoldCriteria(FoldScope::All, true),
        O::NoteSave,
        O::NoteDiscard,
        O::ReviewInPlan,
        O::OnSuggestion("S1".into(), ItemAct::Show),
        O::AcceptAllSuggestions,
        O::AskReviewer,
        O::WriteFinalPlan,
        O::SkipPlanReview,
        O::ChangeDecisions,
        O::Evidence,
        O::Decisions,
        O::ShowResearch(1),
        O::OpenResearch(1),
        O::RerunResearch(1),
        O::StopResearch(1),
        O::OpenPr("https://x/pull/1".into()),
        O::OpenRepos(r()),
        O::UpdatePrHead,
        O::FinishReview,
        O::SubmitReview(Event::Comment),
        O::FixHere,
        O::EditPulls,
        O::WriteSummary,
        O::CheckShip,
        O::UndoShip(r(), ShipStep::Push),
        O::UndoAfter(AfterStep::Close),
        O::UpdateBase(r(), UpdateWay::Merge),
        O::PullBase(r()),
        O::CloseShipped,
        O::ResolveConflicts(r(), false),
        O::ResolveAllConflicts(false),
        O::UpdateAllBases,
        O::ReviewConflictPlan(r()),
        O::StopResolving(r()),
        O::FixCi(r(), false),
        O::RerunShipCi(r()),
        O::PushBase(r()),
        O::FixShipProblem(false),
        O::EditSummary,
        O::Untick(Stage::Plan),
        O::GoToCurrent,
        O::StartOver(s),
        O::NotYet(Stage::Plan),
        O::PickAgent(s, "Claude Code".into()),
        O::PickModel(s),
        O::PickEffort(s),
        O::CycleMachine(s),
        O::StopOnMachine(s),
        O::TakeOver,
        O::HandBack,
        O::InstallSkills,
        O::StartRetro,
        O::ReviewRetro,
        O::CycleAgent(s),
        O::FreshMilestones(true),
        O::FreshFixes(true),
        O::Touch(r()),
        O::RemoveRepo(r()),
        O::AddToFeature(r()),
        O::AddContext(r()),
        O::MakeContext(r()),
        O::DropContext(r()),
        O::Open(PathBuf::from("/nowhere")),
        O::CopyPath,
        O::Stats,
        O::Remove,
        O::New,
        O::Show("other".into()),
    ]
}

/// One word for what a press is.
fn kind(press: &crate::features::Press) -> &'static str {
    use crate::features::Press as P;
    match press {
        P::Acts(_) => "acts",
        P::Ask { .. } => "ask",
        P::Ship { .. } => "ship",
        P::Refused(_) => "refused",
        P::CiFirst { .. } => "ci",
        P::Here => "here",
    }
}

/// What each outcome's press is, on feature `b` with Plan done and Build
/// at work: changed on purpose, changed here.
const TABLE: &str = r#"
Tick => acts
Ship => refused
Finish => refused
ShipRoute("api", Pr) => acts
ShipTick("api", Push) => acts
ShipAfter(Remove) => acts
StartAgent(Build, false) => acts
StartAgent(Build, true) => acts
AddRepository => refused
SendPrompt(Build) => acts
ShowAgent(Build) => here
ShowOwnAgent(1) => here
ShowResolvingAgent => here
ResumeAgent(Build) => acts
OpenDoc(Build) => here
OpenBlocked => here
ApproveDoc(Plan) => refused
Continue(Build) => acts
RunChecks => acts
RunFailed => acts
RerunCheck(0) => acts
StopCheck(0) => acts
StopChecks => acts
StartSandbox => refused
OpenSandbox => here
OpenSandboxPage(0) => here
NextSandboxPage => here
SandboxLan => here
ShowSandbox => here
SandboxShell => here
RestartSandbox => acts
ResetSandbox => ask
StopSandbox => ask
RemoveSandbox => ask
FixSandbox => acts
SandboxLog => here
ShowCheck(0) => here
SkipCheck { repo: "api", command: "test", skip: true } => acts
SetUp => acts
SetupLog => here
Findings => here
FindingsDoc => here
SendFixes => acts
MakeFindingFixes => acts
FixAllFindings => acts
PlanFixes => acts
ReviewFixPlan => here
MakeFixes => acts
ResendFixes => acts
MakeVerifyFixes => acts
OpenRoundPlan(1) => here
PlanChanges => here
DraftChanges(Build, 1) => here
RoundDiff(1) => here
FoldFixRound(1) => here
AskFixPlan => acts
DropFixPlan => ask
EditCommands(Pages) => here
OwnChecks => here
DecideFinding("F1", Fix) => acts
DecideFinding("F1", Reopen) => acts
AskDismiss("F1") => acts
EditFinding("F1") => here
CommentFinding("F1") => acts
DeleteFindingComment("F1") => acts
DeleteOwnFinding("F1") => acts
EditDiffNote(Comment { root: "", path: "", lines: [], text: "", made_in: Source, flag: None }) => here
DeleteDiffNote(Comment { root: "", path: "", lines: [], text: "", made_in: Source, flag: None }) => here
ShowDiffNote(Comment { root: "", path: "", lines: [], text: "", made_in: Source, flag: None }) => here
AddComment => acts
ShowFinding("F1") => here
FindingRefused("no") => here
FoldRound(1) => here
ReviewView(Code) => here
CodeReview => here
ApproveCode => refused
CodeFixes { unplanned: false } => acts
ManualTest => here
Manual(Toggle(0)) => refused
Manual(Write(0)) => refused
Manual(Fail(0, "no")) => refused
Manual(Clear(0)) => refused
Manual(MarkPassed) => acts
Manual(SendFailures) => acts
Manual(MakeFixes) => acts
Manual(EditComment(0)) => refused
Manual(DeleteComment(0)) => refused
FoldCriterion(0, true) => here
ShowShot(0, 0) => here
DeleteShot(0, 0) => here
FoldCard(0, true) => here
FoldCriteria(All, true) => here
NoteSave => here
NoteDiscard => here
ReviewInPlan => here
OnSuggestion("S1", Show) => refused
AcceptAllSuggestions => acts
AskReviewer => acts
WriteFinalPlan => acts
SkipPlanReview => acts
ChangeDecisions => acts
Evidence => here
Decisions => here
ShowResearch(1) => here
OpenResearch(1) => here
RerunResearch(1) => acts
StopResearch(1) => ask
OpenPr("https://x/pull/1") => here
OpenRepos("api") => here
UpdatePrHead => acts
FinishReview => refused
SubmitReview(Comment) => refused
FixHere => here
EditPulls => here
WriteSummary => acts
CheckShip => here
UndoShip("api", Push) => here
UndoAfter(Close) => here
UpdateBase("api", Merge) => ask
PullBase("api") => acts
CloseShipped => here
ResolveConflicts("api", false) => acts
ResolveAllConflicts(false) => acts
UpdateAllBases => refused
ReviewConflictPlan("api") => here
StopResolving("api") => acts
FixCi("api", false) => acts
RerunShipCi("api") => acts
PushBase("api") => refused
FixShipProblem(false) => acts
EditSummary => here
Untick(Plan) => refused
GoToCurrent => here
StartOver(Build) => ask
NotYet(Plan) => refused
PickAgent(Build, "Claude Code") => refused
PickModel(Build) => refused
PickEffort(Build) => refused
CycleMachine(Build) => refused
StopOnMachine(Build) => refused
TakeOver => here
HandBack => here
InstallSkills => here
StartRetro => here
ReviewRetro => here
CycleAgent(Build) => here
FreshMilestones(true) => acts
FreshFixes(true) => acts
Touch("api") => acts
RemoveRepo("api") => here
AddToFeature("api") => here
AddContext("api") => here
MakeContext("api") => here
DropContext("api") => here
Open("/nowhere") => here
CopyPath => here
Stats => here
Remove => here
New => here
Show("other") => here
"#;

#[test]
fn every_outcome_has_one_press() {
    let mut web = View::default();
    web.features.all.insert(
        "acme".into(),
        vec![feature("b", vec![repo("api", true)], 3)],
    );
    let projects = crate::projects::Store::default();
    let rows: Vec<String> = (every_outcome().iter())
        .map(|o| {
            let press = web.web_press(&projects, "acme", "b", o, "text");
            format!("{o:?} => {}", kind(&press))
        })
        .collect();
    let got = rows.join("\n");
    assert_eq!(got.trim(), TABLE.trim(), "\n{got}\n");
}

/// Code review is approved only with nothing holding up its diff, as the
/// client that presses has it read; marked done from its page or not.
#[test]
fn approving_code_review_goes_by_its_diff() {
    use crate::features::Press;
    use crate::flow::Act;
    let mut web = View::default();
    let at = stage_index(Stage::CodeReview);
    let f = feature("b", vec![repo("api", true)], at);
    web.features.all.insert("acme".into(), vec![f]);
    let projects = crate::projects::Store::default();
    let press = |outcome: &PanelOutcome, held: Option<&str>| {
        let held = held.map(str::to_owned);
        web.web_press_read(&projects, "acme", "b", outcome, "", held)
    };
    let approved = Press::Acts(vec![Act::ReadAndTick {
        stage: Stage::CodeReview,
    }]);
    for outcome in [PanelOutcome::ApproveCode, PanelOutcome::Tick] {
        let why = "1 file not viewed: api/a.rs";
        assert_eq!(press(&outcome, Some(why)), Press::Refused(why.into()));
        assert_eq!(press(&outcome, None), approved);
        // Its diff not read, it never goes.
        let unread = web.web_press(&projects, "acme", "b", &outcome, "");
        assert!(matches!(unread, Press::Refused(_)), "{unread:?}");
    }
    // Its comments go to fix at once, asked nothing first.
    for unplanned in [false, true] {
        assert_eq!(
            press(&PanelOutcome::CodeFixes { unplanned }, None),
            Press::Acts(vec![Act::CodeReviewFixes {
                unplanned,
                fresh: None
            }])
        );
    }
}

/// A finding decided while others are left to decide says so with Undo,
/// which opens it again; the last one decided goes on to what comes next.
#[test]
fn a_decided_finding_can_be_undone_while_others_wait() {
    use crate::features::stages::review::ReviewChange;
    use crate::flow::{Act, button::Button};
    let press_on = |states: &[FindingState]| {
        let f = carded(states);
        let (project, slug) = (f.project.clone(), f.slug.clone());
        let id = f.review.as_ref().unwrap().findings[0].id.clone();
        let mut web = View::default();
        web.features.all.insert(project.clone(), vec![f]);
        let outcome = PanelOutcome::DecideFinding(id.clone(), Decision::Fix);
        let projects = crate::projects::Store::default();
        let plan = web.web_press(&projects, &project, &slug, &outcome, "");
        (plan, project, slug, id)
    };
    let (plan, project, slug, id) = press_on(&[FindingState::Open, FindingState::Open]);
    let reopen = Act::Review {
        change: ReviewChange::Decide {
            id: id.clone(),
            decision: Decision::Reopen,
        },
    };
    let undo = Button::Act {
        project,
        slug,
        act: reopen,
    };
    match plan {
        crate::features::Press::Acts(acts) => assert_eq!(
            acts[1],
            Act::AfterDecision {
                done: format!("Finding {id} marked to fix"),
                undo: Some(Box::new(undo)),
            }
        ),
        other => panic!("{other:?}"),
    }
    let (plan, ..) = press_on(&[FindingState::Open, FindingState::Fix]);
    assert!(
        matches!(&plan, crate::features::Press::Acts(acts)
            if matches!(&acts[1], Act::AfterDecision { undo: None, .. })),
        "{plan:?}"
    );
}
