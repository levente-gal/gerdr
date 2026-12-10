//! Outcome facts: what gerdr knows of each `PanelOutcome` beside what it
//! does. The words of its key hint, whether Verify's page offers it while
//! the checks go, and how the phone may press it.
//!
//! One match names every outcome, with no `_` arm (nor in `ItemAct` or
//! `Manual`): a new outcome does not build until its facts are written.

use super::*;
use crate::features::stages::{manual_test::Outcome as Manual, review_cards::ItemAct};

/// What gerdr knows of an outcome, beside what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OutcomeFacts {
    /// What a key doing it is called in the hints; empty for none.
    pub hint: &'static str,
    /// Whether Verify's page offers it while its checks go: what stops
    /// them, what only reads, and what leaves the code they run on be.
    /// Anything else either refuses now or changes the code under them.
    pub during_checks: bool,
    /// How the phone may press a button doing it.
    pub phone: Phone,
}

/// How the phone may press a button doing an outcome (see `phone_page`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phone {
    /// Not at all: it shows or opens something, which needs the desk.
    Hidden,
    Press {
        /// Pressed without a confirm: marking a criterion and picking an
        /// agent or model, undone as easily, and Start over, which gerdr
        /// confirms itself (its confirm is put to the phone).
        quick: bool,
        /// The question of the field its desktop opens, asked before the
        /// press; none for one that acts at once.
        asks: Option<&'static str>,
    },
}

impl Phone {
    pub(crate) fn quick(self) -> bool {
        matches!(self, Self::Press { quick: true, .. })
    }

    pub(crate) fn asks(self) -> Option<&'static str> {
        match self {
            Self::Press { asks, .. } => asks,
            Self::Hidden => None,
        }
    }
}

const CONFIRM: Phone = Phone::Press {
    quick: false,
    asks: None,
};
const QUICK: Phone = Phone::Press {
    quick: true,
    asks: None,
};

const fn asks(question: &'static str) -> Phone {
    Phone::Press {
        quick: false,
        asks: Some(question),
    }
}

/// Only at the desk, not while the checks go.
const fn desk(hint: &'static str) -> OutcomeFacts {
    OutcomeFacts {
        hint,
        during_checks: false,
        phone: Phone::Hidden,
    }
}

/// Pressed from the phone as `phone` says, not while the checks go.
const fn phone(hint: &'static str, phone: Phone) -> OutcomeFacts {
    OutcomeFacts {
        hint,
        during_checks: false,
        phone,
    }
}

impl OutcomeFacts {
    /// The same, offered while the checks go too.
    const fn during(self) -> Self {
        Self {
            during_checks: true,
            ..self
        }
    }
}

impl PanelOutcome {
    /// What gerdr knows of it, beside what it does.
    pub(crate) fn facts(&self) -> OutcomeFacts {
        use PanelOutcome as O;
        use feature::pr_submit::Event;
        match self {
            O::Tick => phone("mark done", CONFIRM),
            // The web view asks with its own Ship sheet (`web_press`).
            O::Ship => phone("ship\u{2026}", QUICK),
            O::Finish => phone("finish\u{2026}", QUICK),
            O::ShipRoute(..) | O::ShipTick(..) | O::ShipAfter(_) => phone("", QUICK),

            // Agents.
            O::StartAgent(..) => phone("start agent", CONFIRM),
            // The web view says why instead (`web_press`).
            O::AddRepository => phone("add repository", QUICK),
            O::SendPrompt(_) => phone("send prompt", CONFIRM),
            O::ShowAgent(_) | O::ShowOwnAgent(_) | O::ShowResolvingAgent => {
                desk("show agent").during()
            }
            O::ShowResearch(_) => desk("show agent"),
            O::ResumeAgent(_) => phone("resume agent", CONFIRM),
            O::Continue(_) => phone("continue", CONFIRM),
            O::PickAgent(..) => phone("", QUICK),
            O::PickModel(_) => phone(
                "",
                Phone::Press {
                    quick: true,
                    asks: Some("The model to start it on (none: the agent's own default)"),
                },
            ),
            O::PickEffort(_) => phone(
                "",
                Phone::Press {
                    quick: true,
                    asks: Some("The effort to start it on (none: the agent's own default)"),
                },
            ),
            O::CycleMachine(_) | O::StopOnMachine(_) => phone("", CONFIRM),
            O::CycleAgent(_) => desk(""),
            O::FreshMilestones(_) | O::FreshFixes(_) => phone("", QUICK),

            // Stage files.
            O::OpenDoc(Stage::Discover) => desk("review brief"),
            O::OpenDoc(_) => desk("review plan"),
            O::OpenBlocked => desk("read why"),
            O::ApproveDoc(_) => phone("approve", CONFIRM),
            O::PlanChanges => desk("show what the final plan changed"),
            O::DraftChanges(..) => desk("show what the draft changed"),
            O::Evidence | O::Decisions => desk("").during(),

            // Verify's checks.
            O::RunChecks => phone("run checks", CONFIRM),
            O::RunFailed | O::RerunCheck(_) => phone("", CONFIRM),
            O::StopCheck(_) | O::StopChecks => phone("", CONFIRM).during(),
            O::ShowCheck(_) => desk("").during(),
            O::SkipCheck { .. } => phone("", CONFIRM),
            O::OwnChecks => desk("this feature's checks").during(),
            O::EditCommands(_) => desk("edit commands").during(),

            // Setup.
            O::SetUp => phone("set up", CONFIRM),
            O::SetupLog => desk("show setup log").during(),

            // The sandbox.
            // Those that ask, the web view asks itself (`web_press`).
            O::StartSandbox => phone("start sandbox\u{2026}", QUICK),
            O::OpenSandbox => desk("open app"),
            O::OpenSandboxPage(_) | O::NextSandboxPage => desk("open page"),
            O::SandboxLan => desk("network"),
            O::ShowSandbox => desk("show terminals"),
            O::SandboxShell => desk("shell in sandbox"),
            O::RestartSandbox => phone("restart sandbox", CONFIRM),
            O::ResetSandbox => phone("reset data\u{2026}", QUICK),
            O::StopSandbox => phone("stop sandbox\u{2026}", QUICK),
            O::RemoveSandbox => phone("remove sandbox\u{2026}", QUICK),
            O::FixSandbox => phone("fix with agent", CONFIRM),
            O::SandboxLog => desk("show log"),

            // AI review's findings.
            O::Findings => desk("review in diff"),
            O::FindingsDoc => desk("open the findings as a page"),
            O::SendFixes => phone("plan fixes", CONFIRM),
            O::MakeFindingFixes => phone("make fixes", CONFIRM),
            O::FixAllFindings => phone("fix all open", CONFIRM),
            O::DecideFinding(..) | O::DeleteFindingComment(_) | O::DeleteOwnFinding(_) => {
                phone("", CONFIRM)
            }
            O::AskDismiss(_) => phone("", asks("Why dismiss it?")),
            O::CommentFinding(_) => phone("", asks("Your comment")),
            O::AddComment => phone("", asks("What should change?")),
            O::EditFinding(_)
            | O::EditDiffNote(_)
            | O::DeleteDiffNote(_)
            | O::ShowDiffNote(_)
            | O::ShowFinding(_)
            | O::FindingRefused(_)
            | O::FoldRound(_)
            | O::ReviewView(_) => desk(""),

            // Fix rounds.
            O::PlanFixes => phone("plan fixes", CONFIRM),
            O::ReviewFixPlan => desk("review fix plan").during(),
            O::MakeFixes | O::MakeVerifyFixes => phone("make fixes", CONFIRM),
            O::ResendFixes => phone("send the fixes again", CONFIRM),
            O::OpenRoundPlan(_) => desk("open the round's plan"),
            O::RoundDiff(_) => desk("show what the fixes changed"),
            O::FoldFixRound(_) => desk(""),
            O::AskFixPlan => phone("ask again", CONFIRM),
            O::DropFixPlan => phone("drop plan\u{2026}", CONFIRM).during(),

            // Code review and Manual test.
            O::CodeReview => desk("review code"),
            O::ManualTest => desk("try the criteria"),
            O::Manual(manual) => match manual {
                Manual::Toggle(_) | Manual::Clear(_) | Manual::Fail(..) => phone("", QUICK),
                Manual::Write(_) => phone("", asks("What went wrong?")),
                Manual::MarkPassed => phone("mark passed", CONFIRM),
                Manual::SendFailures => phone("plan fixes", CONFIRM),
                Manual::MakeFixes => phone("make fixes", CONFIRM),
                Manual::DeleteComment(_) => phone("", CONFIRM),
                Manual::EditComment(_) => phone("", asks("What should change")),
            },
            O::FoldCriterion(..)
            | O::ShowShot(..)
            | O::DeleteShot(..)
            | O::FoldCard(..)
            | O::FoldCriteria(..)
            | O::NoteSave
            | O::NoteDiscard => desk(""),

            // Plan review's suggestions.
            O::ReviewInPlan => desk("review in plan"),
            O::OnSuggestion(_, act) => match act {
                ItemAct::Decide(_) | ItemAct::DeleteComment | ItemAct::DeleteOwn => {
                    phone("", CONFIRM)
                }
                ItemAct::AskRefuse => phone("", asks("Why reject it?")),
                ItemAct::Answer => phone("", asks("Your answer")),
                ItemAct::Comment => phone("", asks("Your comment")),
                ItemAct::Edit | ItemAct::Show | ItemAct::OpenCode => desk(""),
            },
            O::AcceptAllSuggestions => phone("accept all open", CONFIRM),
            O::AskReviewer => phone("ask reviewer", CONFIRM),
            O::WriteFinalPlan => phone("go on", CONFIRM),
            O::SkipPlanReview => phone("skip review", CONFIRM),
            O::ChangeDecisions => phone("change decisions", CONFIRM),

            // Discover's research.
            O::OpenResearch(_) => desk(""),
            O::RerunResearch(_) => phone("", CONFIRM),
            // The web view asks itself, in words of its own (`web_press`).
            O::StopResearch(_) => phone("", QUICK),

            // A pull request's review.
            O::OpenPr(_) => desk("open on GitHub"),
            O::OpenRepos(_) => desk(""),
            O::UpdatePrHead => phone("update to new head", CONFIRM),
            // A desktop does these, asking first (the web view forwards them).
            O::FinishReview => phone("finish\u{2026}", QUICK),
            O::SubmitReview(Event::Comment) => phone("comment\u{2026}", QUICK),
            O::SubmitReview(Event::Approve) => phone("approve\u{2026}", QUICK),
            O::SubmitReview(Event::RequestChanges) => phone("request changes\u{2026}", QUICK),
            O::PushPr(_) => phone("push\u{2026}", QUICK),
            O::FixHere => desk("fix here or comment"),
            O::EditPulls => desk("change pull requests"),

            // Ship.
            O::WriteSummary => phone("write the summary again", CONFIRM),
            O::CheckShip => desk("check again"),
            O::UndoShip(..) => desk("undo\u{2026}"),
            O::UndoAfter(step) => desk(super::ship_page::after_undo_words(*step)),
            O::UpdateBase(..) => desk("update from the base\u{2026}"),
            O::PullBase(_) => phone("pull the base", CONFIRM),
            O::CloseShipped => desk("close the workspace"),
            O::ResolveConflicts(_, true) => phone("plan the resolution", CONFIRM),
            O::ResolveConflicts(_, false) => phone("resolve with an agent", CONFIRM),
            O::ResolveAllConflicts(true) => phone("plan the resolution of all", CONFIRM),
            O::ResolveAllConflicts(false) => phone("resolve all with an agent", CONFIRM),
            O::UpdateAllBases => phone("merge the base into all\u{2026}", CONFIRM),
            O::ReviewConflictPlan(_) => desk("review the plan"),
            O::StopResolving(_) => phone("stop\u{2026}", CONFIRM),
            O::FixCi(..) | O::RerunShipCi(_) | O::FixShipProblem(_) => phone("", CONFIRM),
            // It asks what to ship next, in the Ship sheet (the web view's own).
            O::PushBase(_) => phone("", QUICK),
            O::EditSummary => desk("edit the summary"),

            // Stages.
            O::Untick(_) => phone("reopen", QUICK),
            O::GoToCurrent => desk("go to the current stage").during(),
            O::StartOver(_) => phone("start over\u{2026}", QUICK),
            O::NotYet(_) => phone("", CONFIRM),

            // The feature.
            O::TakeOver
            | O::HandBack
            | O::InstallSkills
            | O::StartRetro
            | O::ReviewRetro
            | O::RemoveRepo(_)
            | O::AddToFeature(_)
            | O::AddContext(_)
            | O::MakeContext(_)
            | O::DropContext(_)
            | O::CopyPath
            | O::Stats
            | O::Remove
            | O::New
            | O::Show(_) => desk(""),
            O::Touch(_) => desk("add to feature"),
            O::Open(_) => desk("open tab"),
        }
    }
}
