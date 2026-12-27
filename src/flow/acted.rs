//! What each command a client sends the flow daemon answers (ADR 0039):
//! one line of the table below per `Act` (or change of a record) whose
//! answer a client reads. The engine answers it as that type
//! (`answer::<A>`), and every client reads it as that type, so the two
//! can't drift apart.
//!
//! `Act` itself stays as it is on the wire: each struct here is only the
//! typed way to make one.

use std::{collections::BTreeMap, path::PathBuf};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::Act;
use crate::feature::{
    self, AfterStep, ContextRepo, KeptHead, Pr, ShipStep, Stage, layout, manual, pr,
    pr_submit::Posted, ship,
};
use crate::features::stages::fix::{FixStart, Go};

/// A command whose answer a client reads: `Answer`, null reading as its
/// default (what the flow answers when it refused and said why).
pub(crate) trait Acted: Into<Act> {
    type Answer: Serialize + DeserializeOwned + Default;
}

/// What the engine answers to `A`, as it goes on the wire.
pub(crate) fn answer<A: Acted>(answer: A::Answer) -> Value {
    serde_json::to_value(answer).unwrap_or_else(|err| {
        tracing::error!("flow: an answer doesn't write: {err}");
        Value::Null
    })
}

/// `A`'s answer, as it came on the wire (`outcome::read_answer`).
pub(crate) fn read<A: Acted>(value: Value) -> Result<A::Answer, serde_json::Error> {
    super::outcome::read_answer(value)
}

/// What an act's answer is, for what a press reads of it
/// (`features::stopped`, `features::why_not`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answers {
    /// Nothing: null.
    Nothing,
    /// Whether it was done: `false` stops a press.
    Done,
    /// Why it wasn't done, if it wasn't: a reason stops a press.
    WhyNot,
    /// Something else.
    Other,
}

/// One struct per answering command, with the `Act` it makes: by default
/// the `Act` of its name with the same fields, else `|a| <the Act>`.
macro_rules! acted {
    (@from $name:ident { $($field:ident),* }) => {
        impl From<$name> for Act {
            #[allow(unused_variables)]
            fn from(a: $name) -> Act {
                Act::$name { $($field: a.$field),* }
            }
        }
    };
    (@from $name:ident { $($field:ident),* } |$a:ident| $act:expr) => {
        impl From<$name> for Act {
            #[allow(unused_variables)]
            fn from($a: $name) -> Act {
                $act
            }
        }
    };
    ($(
        $(#[$meta:meta])*
        $name:ident { $($field:ident : $ty:ty),* $(,)? } => $answer:ty $(= |$a:ident| $act:expr)? ;
    )*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug)]
        pub(crate) struct $name {
            $(pub $field: $ty),*
        }
        impl Acted for $name {
            type Answer = $answer;
        }
        acted!(@from $name { $($field),* } $(|$a| $act)?);
    )*};
}

use crate::features::pr::change::PrChange as PrC;
use crate::features::record_change::RecordChange as RecordC;
use crate::features::shipping::change::ShipChange as ShipC;
use crate::features::stages::manual_test::ManualChange as ManualC;
use crate::features::stages::plan_review::PlanChange as PlanC;
use crate::features::stages::research_change::ResearchChange as ResearchC;
use crate::features::stages::review::ReviewChange as ReviewC;

acted! {
    /// Whether it was approved.
    Approve { stage: Stage } => bool;
    /// Whether it started.
    StartUnplannedFixRound { asked: Stage, what: String, input: PathBuf, plan: String } => bool;
    /// Whether they went.
    MakeUnplannedFixes {} => bool;
    /// The input file written, if any.
    FixInput { what: String, text: String, again: Option<FixStart> } => Option<PathBuf>;
    /// Whether it was sent.
    SendToBuild { asked: Stage, what: String, text: String, again: Option<FixStart> } => bool;
    /// Whether they went.
    MakeFixes {} => bool;
    /// Whether they went.
    FixesGo { go: Go, fresh: Option<bool> } => bool;
    /// The file the comments were kept in, if any.
    KeepComments {} => Option<PathBuf>;
    /// Whether setup started.
    StartSetup { only: Option<Vec<String>> } => bool;
    /// The place it now runs at, if it was taken.
    NextPlace { stage: Stage } => Option<String>;
    /// What moving it here comes to.
    Take { forced: bool } => Option<crate::machines::lease::TakeAnswer>;
    /// Whether it was started over.
    StartOver { stage: Stage } => bool;
    /// How many were left out for changes not committed; none when refused.
    Viewed { files: Vec<feature::viewed::ManyFile>, one: bool } => Option<usize>;
    /// Whether the screenshot was on it.
    DeleteShot { id: String, name: String } => bool;
    /// Whether it started one.
    OwnAgent {
        command: String,
        task: Option<Box<crate::features::stages::agents::OwnTask>>,
    } => bool;
    /// The new feature's slug, or none.
    MakeFeature {
        title: String,
        then: crate::features::starting::Then,
        focus: bool,
        work: Box<crate::features::starting::Work>,
        was: Option<String>,
    } => Option<String>;
    /// The new feature's slug.
    StartFromIssue {
        from: Option<PathBuf>,
        issue: Box<crate::inbox::issues::Issue>,
        web: Option<Box<crate::features::starting::WebIssue>>,
    } => String;
    /// Whether it was added.
    AddContext { repo: ContextRepo } => bool;
    /// The repository dropped, for Undo.
    DropContext { key: String } => Option<ContextRepo>;
    /// Whether it came back.
    RestoreContext { repo: ContextRepo } => bool;
    /// The new review's slug.
    StartReview {
        root: Box<layout::Root>,
        links: Vec<layout::LinkSpec>,
        picks: Vec<crate::features::pr::review::Pick>,
        title: String,
        reviewer: Option<String>,
    } => String;
    /// Why not, if not.
    StopResearch { id: u32 } => Option<String>;
    /// Why not, if not.
    DocComment {
        file: crate::features::stages::doc_review::DocFile,
        change: crate::features::stages::doc_review::DocCommentChange,
    } => Option<String>;
    /// Why not, if not.
    CodeComment { change: crate::features::stages::doc_review::DocCommentChange } => Option<String>;
    /// Why not, if not.
    CodeReviewFixes { unplanned: bool } => Option<String>;
    /// The words held for its compact, taken back.
    ChatTakeBack { pane: String } => Option<String>
        = |a| Act::Chat { pane: a.pane, op: super::ChatOp::TakeBack };
    /// A stage agent's `sandbox-run`: what came of it, as it tells the agent.
    AgentSandboxRun { run: crate::features::stages::gerdr_sandbox::SandboxAct }
        => Option<Result<crate::features::stages::gerdr_sandbox::Asked, String>>
        = |a| Act::SandboxRun { run: a.run, by_agent: true };

    /// Whether its agent resumes.
    RecordStagePaneGone { stage: Stage } => bool
        = |a| Act::Record { change: RecordC::StagePaneGone { stage: a.stage } };
    /// The base it had, if the repository is the feature's.
    RecordSetBase { repo: String, to: (String, String) } => Option<(String, String)>
        = |a| Act::Record { change: RecordC::SetBase { repo: a.repo, to: a.to } };
    /// Whether they were saved.
    RecordChecks {
        checks: BTreeMap<String, Vec<String>>,
        skip: BTreeMap<String, Vec<String>>,
    } => bool
        = |a| Act::Record { change: RecordC::Checks { checks: a.checks, skip: a.skip } };

    /// What to tell of it, and whether it moved; none if nothing.
    PrRead { key: String, read: pr::Remote } => Option<(String, bool)>
        = |a| Act::Pr { change: Box::new(PrC::Read { key: a.key, read: a.read }) };
    /// What each moved pull request says.
    PrHeadMoved { moved: Vec<(String, layout::MovedPr)> } => Vec<String>
        = |a| Act::Pr { change: Box::new(PrC::HeadMoved { moved: a.moved }) };
    /// What its finish says, if it finished.
    PrFinish {} => Option<String> = |a| Act::Pr { change: Box::new(PrC::Finish) };
    /// The title it had.
    PrTitle { title: String } => String
        = |a| Act::Pr { change: Box::new(PrC::Title { title: a.title }) };
    /// The title it had, and the one it has.
    PrAdded {
        made: Vec<(feature::Link, layout::Created)>,
        repos: Vec<feature::Repo>,
        pulls: Vec<pr::PullRef>,
    } => (String, String)
        = |a| Act::Pr {
            change: Box::new(PrC::Added { made: a.made, repos: a.repos, pulls: a.pulls }),
        };

    /// What was removed, if anything.
    ShipReposRemoved { to_context: bool, results: Vec<(String, Result<(), String>)> }
        => Option<crate::features::removal_model::Removed>
        = |a| Act::Ship {
            change: Box::new(ShipC::ReposRemoved { to_context: a.to_context, results: a.results }),
        };
    /// What its finish says, if it finished.
    ShipFinish { unshipped: bool } => Option<String>
        = |a| Act::Ship { change: Box::new(ShipC::Finish { unshipped: a.unshipped }) };
    /// How the squash ended, if it was kept.
    ShipSquashed { squash: Vec<ship::Action>, done: ship::Squashed }
        => Option<crate::features::ship_model::SquashEnd>
        = |a| Act::Ship { change: Box::new(ShipC::Squashed { squash: a.squash, done: a.done }) };
    /// What shipping came to, if it was kept.
    ShipShipped {
        patch: Option<String>,
        squashing: bool,
        pushed: Vec<String>,
        ran: ship::Ran,
        result: Result<Vec<Pr>, (String, Vec<Pr>)>,
    } => Option<crate::features::ship_model::Shipped>
        = |a| Act::Ship {
            change: Box::new(ShipC::Shipped {
                patch: a.patch,
                squashing: a.squashing,
                pushed: a.pushed,
                ran: a.ran,
                result: a.result,
            }),
        };
    /// What each undone step says.
    ShipUndone { undone: Vec<(String, ShipStep)>, failed: Option<String> } => Vec<String>
        = |a| Act::Ship { change: Box::new(ShipC::Undone { undone: a.undone, failed: a.failed }) };
    /// Whether it stopped.
    ShipResolvingStopped { committed: Vec<String> } => bool
        = |a| Act::Ship { change: Box::new(ShipC::ResolvingStopped { committed: a.committed }) };
    /// Whether it was opened.
    ShipOpenForFix { log: String } => bool
        = |a| Act::Ship { change: Box::new(ShipC::OpenForFix { log: a.log }) };
    /// Whether it was kept.
    ShipProblem { why: Option<String> } => bool
        = |a| Act::Ship { change: Box::new(ShipC::Problem { why: a.why }) };
    /// What to say of it, if it was kept.
    ShipPosted { findings: Vec<String>, manual: bool, posted: Posted } => Option<String>
        = |a| Act::Ship {
            change: Box::new(ShipC::Posted {
                findings: a.findings,
                manual: a.manual,
                posted: a.posted,
            }),
        };
    /// What to say, whether it goes back, and whether it goes on; none if
    /// it can't.
    ShipFixHere { head_repos: Option<Vec<(String, String)>> } => Option<(String, bool, bool)>
        = |a| Act::Ship { change: Box::new(ShipC::FixHere { head_repos: a.head_repos }) };
    /// Whether it was kept.
    ShipAfterRan { step: AfterStep, tabs: Vec<Value>, heads: Vec<KeptHead> } => bool
        = |a| Act::Ship {
            change: Box::new(ShipC::AfterRan { step: a.step, tabs: a.tabs, heads: a.heads }),
        };
    /// Whether it was undone.
    ShipAfterUndid { step: AfterStep } => bool
        = |a| Act::Ship { change: Box::new(ShipC::AfterUndid { step: a.step }) };
    /// Whether it was abandoned, and its folders back, if it came back.
    ShipRestored {} => Option<(bool, Vec<PathBuf>)> = |a| Act::Ship { change: Box::new(ShipC::Restored) };

    /// Whether they were added: the criterion failed.
    ManualAddShots { id: String, shots: Vec<String> } => bool
        = |a| Act::Manual { change: ManualC::AddShots { id: a.id, shots: a.shots } };
    /// The new issue's id.
    ManualAddComment { text: String, patch: String } => Option<String>
        = |a| Act::Manual { change: ManualC::AddComment { text: a.text, patch: a.patch } };
    /// The text it had, if it is there.
    ManualEditComment { id: String, text: String, patch: String } => Option<String>
        = |a| Act::Manual {
            change: ManualC::EditComment { id: a.id, text: a.text, patch: a.patch },
        };
    /// What was removed, for Undo.
    ManualDeleteComment { id: String } => Option<manual::Removed>
        = |a| Act::Manual { change: ManualC::DeleteComment { id: a.id } };
    /// Whether it came back.
    ManualRestoreComment { removed: Box<manual::Removed> } => bool
        = |a| Act::Manual { change: ManualC::RestoreComment { removed: a.removed } };

    /// Whether it was kept.
    ReviewNote { id: String, note: String } => bool
        = |a| Act::Review { change: ReviewC::Note { id: a.id, note: a.note } };
    /// Whether it came back.
    ReviewRestoreOwn { at: usize, finding: Box<crate::feature::review_import::Finding> } => bool
        = |a| Act::Review { change: ReviewC::RestoreOwn { at: a.at, finding: a.finding } };
    /// Whether it was kept.
    ReviewEdit { id: String, fix: String } => bool
        = |a| Act::Review { change: ReviewC::Edit { id: a.id, fix: a.fix } };
    /// Whether it was kept.
    ReviewEditOwn { id: String, text: String } => bool
        = |a| Act::Review { change: ReviewC::EditOwn { id: a.id, text: a.text } };
    /// The new comment's id.
    ReviewAdd { text: String } => Option<String>
        = |a| Act::Review { change: ReviewC::Add { text: a.text } };

    /// Whether they were new.
    ResearchAsked { asks: Vec<crate::feature::artifacts::Ask> } => bool
        = |a| Act::Research { change: ResearchC::Asked { asks: a.asks } };
    /// Whether it wasn't running already.
    ResearchStarted { id: u32, agent: String, pane: String } => bool
        = |a| Act::Research { change: ResearchC::Started { id: a.id, agent: a.agent, pane: a.pane } };
    /// Whether it wasn't taken in already.
    ResearchAnswered { id: u32 } => bool
        = |a| Act::Research { change: ResearchC::Answered { id: a.id } };
    /// Why not, if not.
    ResearchRerun { id: u32 } => Option<String>
        = |a| Act::Research { change: ResearchC::Rerun { id: a.id } };

    /// Whether it was decided.
    PlanDecide {
        id: String,
        decision: crate::feature::plan_review::Decision,
        logged: String,
    } => bool
        = |a| Act::PlanReview {
            change: PlanC::Decide { id: a.id, decision: a.decision, logged: a.logged },
        };
    /// The ids accepted.
    PlanAcceptAll {} => Option<Vec<String>> = |a| Act::PlanReview { change: PlanC::AcceptAll };
    /// How many are open again.
    PlanReopenAll { ids: Vec<String> } => Option<usize>
        = |a| Act::PlanReview { change: PlanC::ReopenAll { ids: a.ids } };
    /// Whether it was kept.
    PlanNote { id: String, note: String } => bool
        = |a| Act::PlanReview { change: PlanC::Note { id: a.id, note: a.note } };
    /// The new suggestion's id.
    PlanAdd { text: String } => Option<String>
        = |a| Act::PlanReview { change: PlanC::Add { text: a.text } };
    /// Whether it was kept.
    PlanEditChange { id: String, text: String } => bool
        = |a| Act::PlanReview { change: PlanC::EditChange { id: a.id, text: a.text } };
    /// Whether it was kept.
    PlanEditOwn { id: String, text: String } => bool
        = |a| Act::PlanReview { change: PlanC::EditOwn { id: a.id, text: a.text } };
    /// Where it was and what it was, for Undo.
    PlanDeleteOwn { id: String } => Option<(usize, crate::feature::plan_review::Suggestion)>
        = |a| Act::PlanReview { change: PlanC::DeleteOwn { id: a.id } };
    /// Whether it came back.
    PlanRestore { at: usize, suggestion: Box<crate::feature::plan_review::Suggestion> } => bool
        = |a| Act::PlanReview { change: PlanC::Restore { at: a.at, suggestion: a.suggestion } };
}

impl Act {
    /// What the engine answers to it. Every act is listed, with no
    /// catch-all: a new one says what it answers before it compiles.
    pub(crate) fn answers(&self) -> Answers {
        use crate::features::stages::sandbox_change::SandboxChange as SandboxC;
        use super::ChatOp;
        use Answers::{Done, Nothing, Other, WhyNot};
        match self {
            Act::Approve { .. }
            | Act::StartUnplannedFixRound { .. }
            | Act::MakeUnplannedFixes
            | Act::SendToBuild { .. }
            | Act::MakeFixes
            | Act::FixesGo { .. }
            | Act::StartSetup { .. }
            | Act::StartOver { .. }
            | Act::DeleteShot { .. }
            | Act::OwnAgent { .. }
            | Act::AddContext { .. }
            | Act::RestoreContext { .. } => Done,
            Act::FixInput { .. }
            | Act::KeepComments
            | Act::NextPlace { .. }
            | Act::Take { .. }
            | Act::Viewed { .. }
            | Act::MakeFeature { .. }
            | Act::StartFromIssue { .. }
            | Act::DropContext { .. }
            | Act::StartReview { .. }
            | Act::SandboxRun { by_agent: true, .. }
            | Act::Chat {
                op: ChatOp::TakeBack,
                ..
            } => Other,
            Act::StopResearch { .. }
            | Act::DocComment { .. }
            | Act::CodeComment { .. }
            | Act::CodeReviewFixes { .. } => WhyNot,
            Act::Start { .. }
            | Act::Resume { .. }
            | Act::Send { .. }
            | Act::Continue { .. }
            | Act::SendBack { .. }
            | Act::FreshFixes { .. }
            | Act::FreshMilestones { .. }
            | Act::FixRoundGivesBack { .. }
            | Act::FixRoundAsked { .. }
            | Act::FindingsGo { .. }
            | Act::OfferFixes { .. }
            | Act::AfterDecision { .. }
            | Act::VerifyFixesGo { .. }
            | Act::PlanVerifyFixes
            | Act::MakeVerifyFixes
            | Act::FixPlanSendBack { .. }
            | Act::DropFixPlan
            | Act::HoldFixGroup
            | Act::Unanswered { .. }
            | Act::AskFixPlan
            | Act::WriteFinalPlan
            | Act::WriteSummary
            | Act::ChangeDecisions
            | Act::SkipPlanReview
            | Act::AskReviewer
            | Act::CloseParkedReviewer
            | Act::SetUpAgain
            | Act::RunVerify
            | Act::Recheck
            | Act::BackToVerify
            | Act::LoadCriteria
            | Act::StopChecks { .. }
            | Act::RerunFailedChecks
            | Act::RerunCheck { .. }
            | Act::StartRetro { .. }
            | Act::CloseRetroAgent
            | Act::StopOnMachine { .. }
            | Act::StopTake
            | Act::HandBack
            | Act::SandboxAfar { .. }
            | Act::ReadAndTick { .. }
            | Act::Tick { .. }
            | Act::RefreshGraphs { .. }
            | Act::Reopen { .. }
            | Act::PickAgent { .. }
            | Act::StagePick { .. }
            | Act::CommentFixRound
            | Act::SentBackComments { .. }
            | Act::Chat {
                op: ChatOp::Drive(_) | ChatOp::Answer { .. } | ChatOp::CompactSend { .. },
                ..
            }
            | Act::Starting { .. }
            | Act::RetroFeature
            | Act::RetroCreated { .. }
            | Act::RetroFiled { .. }
            | Act::SandboxRun { by_agent: false, .. }
            | Act::TabClosed { .. }
            | Act::Touch { .. }
            | Act::LinkRepos { .. }
            | Act::UpdatePrHead
            | Act::ReadPrReviews
            | Act::AddPulls { .. }
            | Act::FinishReview
            | Act::ShipRun { .. }
            | Act::ManualPassed
            | Act::ManualFixesGo { .. }
            | Act::Probe { .. } => Nothing,
            Act::Record { change } => match change {
                RecordC::StagePaneGone { .. } | RecordC::Checks { .. } => Done,
                RecordC::SetBase { .. } => Other,
                RecordC::Log { .. } | RecordC::CheckCardOff { .. } | RecordC::Touched { .. } => {
                    Nothing
                }
            },
            Act::Pr { change } => match **change {
                PrC::Read { .. }
                | PrC::HeadMoved { .. }
                | PrC::Finish
                | PrC::Title { .. }
                | PrC::Added { .. } => Other,
            },
            Act::Ship { change } => match **change {
                ShipC::Settle
                | ShipC::Route { .. }
                | ShipC::Step { .. }
                | ShipC::After { .. }
                | ShipC::CleanupFailed { .. }
                | ShipC::Removed { .. }
                | ShipC::Resolving { .. }
                | ShipC::ResolvingStopped { .. }
                | ShipC::BaseUpdated { .. }
                | ShipC::SummaryAsked { .. }
                | ShipC::OpenForFix { .. }
                | ShipC::Problem { .. }
                | ShipC::AfterRan { .. }
                | ShipC::AfterUndid { .. } => Done,
                ShipC::ReposRemoved { .. }
                | ShipC::Finish { .. }
                | ShipC::Squashed { .. }
                | ShipC::Shipped { .. }
                | ShipC::Undone { .. }
                | ShipC::Posted { .. }
                | ShipC::FixHere { .. }
                | ShipC::Restored => Other,
            },
            Act::Manual { change } => match change {
                ManualC::Clear { .. }
                | ManualC::AddShots { .. }
                | ManualC::RestoreComment { .. } => Done,
                ManualC::AddComment { .. }
                | ManualC::EditComment { .. }
                | ManualC::DeleteComment { .. } => Other,
                ManualC::Mark { .. } | ManualC::Place { .. } | ManualC::Sent { .. } => Nothing,
            },
            Act::Sandbox { change } => match **change {
                SandboxC::Picked { .. }
                | SandboxC::Starting { .. }
                | SandboxC::Started { .. }
                | SandboxC::Panes { .. }
                | SandboxC::Shell { .. }
                | SandboxC::StopFailed { .. }
                | SandboxC::Stopped { .. }
                | SandboxC::AskedFrom { .. } => Done,
                SandboxC::Take => Other,
                SandboxC::Pages { .. } => Nothing,
            },
            Act::Review { change } => match change {
                ReviewC::Decide { .. }
                | ReviewC::Note { .. }
                | ReviewC::RestoreOwn { .. }
                | ReviewC::Edit { .. }
                | ReviewC::EditOwn { .. } => Done,
                ReviewC::FixAll | ReviewC::DeleteOwn { .. } | ReviewC::Add { .. } => Other,
            },
            Act::Research { change } => match change {
                ResearchC::Asked { .. } | ResearchC::Started { .. } | ResearchC::Answered { .. } => {
                    Done
                }
                ResearchC::Rerun { .. } => WhyNot,
                ResearchC::Stopped { .. } => Nothing,
            },
            Act::PlanReview { change } => match change {
                PlanC::Decide { .. }
                | PlanC::Note { .. }
                | PlanC::EditChange { .. }
                | PlanC::EditOwn { .. }
                | PlanC::Restore { .. } => Done,
                PlanC::AcceptAll
                | PlanC::ReopenAll { .. }
                | PlanC::Add { .. }
                | PlanC::DeleteOwn { .. } => Other,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{stopped, why_not};
    use serde_json::json;

    #[test]
    fn what_an_act_answers_decides_what_stops_a_press() {
        let approve: Act = Approve { stage: Stage::Build }.into();
        assert_eq!(approve.answers(), Answers::Done);
        assert!(stopped(&approve, &json!(false), &[]));
        assert!(!stopped(&approve, &json!(true), &[]));

        let rerun: Act = ResearchRerun { id: 1 }.into();
        assert_eq!(rerun.answers(), Answers::WhyNot);
        assert_eq!(why_not(&rerun, &json!("busy")), Some("busy"));
        assert!(stopped(&rerun, &json!("busy"), &[]));
        assert!(!stopped(&rerun, &Value::Null, &[]));

        // A string that isn't why not, and a false that isn't "not done".
        let next: Act = NextPlace { stage: Stage::Build }.into();
        assert_eq!(next.answers(), Answers::Other);
        assert_eq!(why_not(&next, &json!("elsewhere")), None);
        assert!(!stopped(&next, &json!("elsewhere"), &[]));
        let probe = Act::Probe { prs: false, fetch: false };
        assert_eq!(probe.answers(), Answers::Nothing);
        assert!(!stopped(&probe, &json!(false), &[]));
    }

    #[test]
    fn a_typed_act_is_the_act_of_its_name_on_the_wire() {
        let typed: Act = StopResearch { id: 3 }.into();
        assert_eq!(typed, Act::StopResearch { id: 3 });
        let change: Act = ReviewAdd { text: "t".into() }.into();
        assert_eq!(change, Act::Review { change: ReviewC::Add { text: "t".into() } });
        assert_eq!(answer::<Take>(None), Value::Null);
    }
}
