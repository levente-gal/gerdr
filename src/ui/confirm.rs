//! A dialog asking to confirm something that can't be undone: closing a
//! pane, a tab, a workspace or an agent where something runs, stopping a
//! project's session, forgetting a project whose session runs. A title, a
//! line saying what it stops, Cancel and the button doing it, in the
//! error colour.
//!
//! Every way to close or stop goes through here (see `Gerdr::close_pane`,
//! `close_tab`, `close_workspace`, `close_agent`, `stop_project`,
//! `forget_project`): it asks only when something runs or would be lost,
//! and does it at once otherwise.
//!
//! Left/Right and Tab move between the buttons, Enter presses the selected
//! one (Cancel, by default: the action is never a slip of Enter), Esc
//! cancels. A dialog may have a plain button between the two, doing the
//! other way of it (`ask_or`).

#[cfg(feature = "desktop")]
mod desktop;

use xkeysym::Keysym;

use crate::{
    agents::AgentKey,
    chrome::{self, AgentView, ConfirmView},
    geometry::{Logical, Point},
    panes::{
        herdr::{self, AgentStatus},
        keep,
        profile_import::Source,
    },
    projects::Stops,
};

/// Cancel, the first and the default.
const CANCEL: usize = 0;

/// What confirming does.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum Then {
    /// Stop this stage's agent on another machine: project, feature, stage.
    StopOnMachine(String, String, crate::feature::Stage),
    /// Take this feature over from a machine that can't be asked: project, feature.
    TakeOver(String, String),
    /// Stop or discard the start of a feature being made: project, slug.
    EndStarting { project: String, slug: String },
    /// Open this feature's sandbox to the network: project, feature.
    OpenSandboxLan(String, String),
    /// Start this stage's agent afresh, ending the one at work, here or on
    /// another machine.
    FreshOnMachine(String, String, crate::feature::Stage),
    /// Close the agent of this card (see `Gerdr::close_agent`).
    CloseAgent(AgentKey),
    /// Dismiss these checks' cards, closing the panes of those still
    /// running (see `Gerdr::dismiss_checks`).
    DismissChecks(Vec<AgentKey>),
    /// Close this pane of the active tab (see `Gerdr::close_pane`).
    ClosePane(u32),
    /// Close the tab of the active workspace holding these panes (see
    /// `Gerdr::close_tab`), wherever it is by then.
    CloseTab(Vec<u32>),
    /// Close the workspace holding these panes (see
    /// `Gerdr::close_workspace`), wherever it is by then.
    CloseWorkspace(Vec<u32>),
    /// Stop the run commands, then close the Run workspace holding these
    /// panes.
    CloseRuns(Vec<u32>),
    /// Close those of these tabs (`Tab::id`) still holding old agents only
    /// (see `Gerdr::close_old_agent_tabs`).
    CloseOldAgentTabs(Vec<u64>),
    /// Stop what `Stops` says of this project (see `Gerdr::stop_project`).
    StopProject(String, Stops),
    /// Trust what this project runs (see `projects::trust`), then show it
    /// as `Gerdr::enter_project` does with `enter` (pick, folders), or,
    /// without, run its start commands. `seen` is the `trust::digest` the
    /// question showed: commands changed since are not trusted, and ask
    /// again.
    TrustStart {
        id: String,
        enter: Option<(bool, Vec<std::path::PathBuf>)>,
        seen: String,
    },
    /// Trust what this project runs, then ask the flow daemon to start its
    /// run command `only`, or all Start starts (see `Gerdr::run_start`).
    /// `seen` as in `TrustStart`.
    TrustRuns {
        id: String,
        only: Option<String>,
        seen: String,
    },
    /// Clone the missing repositories of this project's shared file in
    /// `home` and run their setup commands (see `Gerdr::clone_missing_in`).
    /// `seen` is the `clones::digest` the question showed: what changed
    /// since asks again.
    CloneMissing {
        id: String,
        home: std::path::PathBuf,
        seen: String,
    },
    /// Stop this project's session and apps, then forget it (see
    /// `Gerdr::forget_project`).
    ForgetProject(String),
    /// Stop this project's session and apps, then give it the second id
    /// (see `Gerdr::change_project_id`).
    ChangeProjectId(String, String),
    /// Write the user's item into this project's shared file (see
    /// `Gerdr::port_shared`).
    PortShared { project: String, key: String },
    /// Raise the inotify limit (see `Gerdr::raise_inotify_limit`).
    RaiseInotifyLimit,
    /// Stop the apps this project keeps running (see `Gerdr::stop_kept`).
    StopKept(String),
    /// Close this profile's app, import it, start the app again (see
    /// `Gerdr::import_profile`).
    ImportProfile(Source),
    /// Stop this project's feature's sandbox (see `feature_sandbox`).
    StopSandbox {
        project: String,
        slug: String,
        what: crate::features::stages::gerdr_sandbox::StopFor,
    },
    /// Remove what sandboxes of features that are gone left.
    RemoveSandboxLeftovers(Vec<crate::features::stages::gerdr_sandbox::LeftStack>),
    /// Forget machine `name`, whose sandboxes stay on it.
    RemoveMachine(String),
    /// Merge machine `drop` into `keep`, the same machine (see
    /// `Gerdr::merge_machines`).
    MergeMachines { keep: String, drop: String },
    /// Delete the AI work kept of this project's feature, called `title`
    /// (see `Gerdr::delete_ai_work`).
    DeleteAiWork {
        project: String,
        slug: String,
        title: String,
    },
    /// Delete screenshot `name` of criterion `id` of this project's feature
    /// (see `Gerdr::delete_shot`).
    DeleteShot {
        project: String,
        slug: String,
        id: String,
        name: String,
    },
    /// Remove the worktrees of this project's feature, `force`: with the
    /// work they hold; abandon it if `abandon` (see
    /// `Gerdr::remove_feature`).
    RemoveFeature {
        project: String,
        slug: String,
        abandon: bool,
        force: bool,
    },
    /// Take these repositories (`Repo::key`) out of this project's feature,
    /// `force`: with the work their worktrees hold, `to_context`: staying on
    /// as context (see `Gerdr::remove_repos`).
    RemoveRepos {
        project: String,
        slug: String,
        keys: Vec<String>,
        force: bool,
        to_context: bool,
    },
    /// Ship this project's feature as its Ship check said (see
    /// `Gerdr::ship_feature`).
    ShipFeature { project: String, slug: String },
    /// File a shipped feature's retro's or a project run's proposals as
    /// issues for the team.
    FileProposals(crate::feature::filing::Origin),
    /// Make a shipped feature's retro one new feature.
    RetroFeature { project: String, slug: String },
    /// Make a project run's proposals one new feature.
    RunFeature(u64),
    /// Start a project run of this kind without the skills it names.
    StartRun(crate::features::project_run::RunKind),
    /// Start a shipped feature's retro without the skills it works by.
    StartRetro { project: String, slug: String },
    /// Start a shipped feature's retro again, its quiet retro agent
    /// closing as the new one starts (see `Gerdr::retro_again`).
    RetroAgain { project: String, slug: String },
    /// Start this stage's agent of this project's feature without the
    /// skills it works by.
    StartStage {
        project: String,
        slug: String,
        stage: crate::feature::Stage,
    },
    /// Install the skills a run works by, by these lines.
    InstallSkills(Vec<String>),
    /// Submit this project's pull request review to GitHub as `event` (see
    /// `pr_post`).
    SubmitReview {
        project: String,
        slug: String,
        event: crate::feature::pr_submit::Event,
    },
    /// Push the user's own pull request review's commits to GitHub: only
    /// repository `only`'s, when given.
    PushPr {
        project: String,
        slug: String,
        only: Option<String>,
    },
    /// Fix someone else's pull requests here, each pushing to its
    /// `head_repos` entry (its `PullRef::repo`, the repository on GitHub).
    FixHere {
        project: String,
        slug: String,
        head_repos: Vec<(String, String)>,
    },
    /// Approve this stage of this project's feature, its review comments
    /// deleted unsent (see `Gerdr::approve_doc_now`).
    /// Make the fixes of this feature's plan, its comments unsent (see
    /// `Gerdr::make_fixes_now`).
    MakeFixes { project: String, slug: String },
    /// Drop this feature's open fix plan (see `Gerdr::drop_fix_plan`).
    DropFixPlan { project: String, slug: String },
    /// Send this feature's fixes to a fresh Build agent or to the open one
    /// (`fresh`), and start them again (see `Gerdr::fix_agent_picked`).
    FixAgent {
        project: String,
        slug: String,
        fresh: bool,
        again: crate::features::stages::fix::FixStart,
    },
    /// Send this feature's fixes as `go` says, to a fresh Build agent or to
    /// the one that planned them (`fresh`) (see `Gerdr::fixes_agent_picked`).
    FixesGo {
        project: String,
        slug: String,
        go: crate::features::stages::fix::Go,
        fresh: bool,
    },
    /// Allow the plan of this chat item its pane's agent waits on, its
    /// review comments deleted unsent (see `Gerdr::allow_chat_plan_now`).
    AllowChatPlan { pane_id: String, item_id: String },
    ApproveStage {
        project: String,
        slug: String,
        stage: crate::feature::Stage,
    },
    /// Reopen this stage of this project's feature, the next stage's agent
    /// stopped (see `Gerdr::reopen_stage_now`).
    ReopenStage {
        project: String,
        slug: String,
        stage: crate::feature::Stage,
    },
    /// Start this current stage of this project's feature over (see
    /// `Gerdr::start_over_now`).
    SkipPlanReview { project: String, slug: String },
    /// Go back from the final plan to the decisions on the suggestions (see
    /// `Gerdr::change_decisions_now`).
    ChangeDecisions { project: String, slug: String },
    StartOverStage {
        project: String,
        slug: String,
        stage: crate::feature::Stage,
    },
    /// Finish this project's feature with nothing shipped (see
    /// `Gerdr::finish_unshipped`).
    FinishFeature { project: String, slug: String },
    /// Finish this project's pull request review, its pull request ended
    /// (see `Gerdr::finish_pr_review`).
    FinishPrReview { project: String, slug: String },
    /// Undo this step shipping ran for this repository of this project's
    /// feature (see `Gerdr::undo_ship`).
    UndoShip {
        project: String,
        slug: String,
        repo: String,
        step: crate::feature::ShipStep,
    },
    /// Stop the conflicts this project's feature's agent takes on (see
    /// `Gerdr::stop_resolving`).
    StopResolving { project: String, slug: String },
    /// Take these repositories' bases into this project's feature's
    /// branch (see `Gerdr::update_base`).
    UpdateBase {
        project: String,
        slug: String,
        repos: Vec<String>,
        way: crate::feature::UpdateWay,
    },
    /// Move this repository's base on to origin's, which this project's
    /// feature's branch took in (see `Gerdr::pull_base`).
    PullBase {
        project: String,
        slug: String,
        repo: String,
    },
    /// Close this project's shipped feature's workspace, kept to reopen
    /// (see `Gerdr::ask_close_shipped`).
    CloseShipped { project: String, slug: String },
}

/// The confirm dialog's state, while it is open.
#[derive(Debug)]
pub struct ConfirmDialog {
    pub title: String,
    /// What confirming does, in a line.
    pub body: String,
    /// The label of the button doing it.
    pub go: &'static str,
    pub then: Then,
    /// A plain button between Cancel and `go`, doing the other way of it.
    pub other: Option<(&'static str, Then)>,
    /// The selected button: 0 Cancel, then `other` if there is one, the
    /// last the one doing it.
    pub selected: usize,
    /// The button under the pointer.
    pub hover: Option<usize>,
}

impl Then {
    /// Whether doing it loses something that can't be had back (work, a
    /// process, a record): its button is red then. Going on in the flow
    /// (ship, approve, finish, change decisions) is not, and gets the
    /// primary button, so red keeps meaning "lost".
    pub fn loses(&self) -> bool {
        !matches!(
            self,
            Then::TakeOver(..)
                | Then::TrustStart { .. }
                | Then::TrustRuns { .. }
                | Then::CloneMissing { .. }
                | Then::PortShared { .. }
                | Then::ChangeProjectId(..)
                | Then::ImportProfile(..)
                | Then::ShipFeature { .. }
                | Then::FileProposals(_)
                | Then::RetroFeature { .. }
                | Then::RunFeature(_)
                | Then::StartRun(_)
                | Then::StartRetro { .. }
                | Then::StartStage { .. }
                | Then::InstallSkills(_)
                | Then::SubmitReview { .. }
                | Then::PushPr { .. }
                | Then::FixHere { .. }
                | Then::MakeFixes { .. }
                | Then::FixAgent { .. }
                | Then::FixesGo { .. }
                | Then::ApproveStage { .. }
                | Then::AllowChatPlan { .. }
                | Then::ReopenStage { .. }
                | Then::SkipPlanReview { .. }
                | Then::ChangeDecisions { .. }
                | Then::FinishFeature { .. }
                | Then::FinishPrReview { .. }
                | Then::UpdateBase { .. }
                | Then::PullBase { .. }
        )
    }
}

/// What making the fixes with `count` comments on the fix plan unsent asks:
/// its title and body; `back`, Send back is there to send them.
pub(crate) fn make_fixes_unsent_words(count: usize, back: bool) -> (String, String) {
    let title = match count {
        1 => "Make the fixes with 1 comment unsent?".to_owned(),
        n => format!("Make the fixes with {n} comments unsent?"),
    };
    let mut body = format!(
        "The comments on {} are deleted, not sent to its agent.",
        crate::feature::fix_round::FILE
    );
    if back {
        body.push_str(" Send back sends them.");
    }
    (title, body)
}

/// What approving `name` asks while `count` comments on it are unsent: its
/// title and body.
pub(crate) fn approve_unsent_words(name: &str, count: usize) -> (String, String) {
    let title = match count {
        1 => "Approve with 1 comment unsent?".to_owned(),
        n => format!("Approve with {n} comments unsent?"),
    };
    let body =
        format!("The comments on {name} are deleted, not sent to its agent. Send back sends them.");
    (title, body)
}

/// What the confirm dialog asks gerdr to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Go,
    /// Its `other` button.
    Other,
    Cancel,
}

impl ConfirmDialog {
    /// What the chrome draws of the dialog.
    pub fn view(&self) -> ConfirmView {
        ConfirmView {
            title: self.title.clone(),
            body: self.body.clone(),
            go: self.go,
            other: self.other.as_ref().map(|(label, _)| *label),
            selected: self.selected,
            hover: self.hover,
            loses: self.then.loses(),
        }
    }

    /// How many buttons it has: Cancel, `other`, the one doing it.
    fn buttons(&self) -> usize {
        2 + usize::from(self.other.is_some())
    }

    fn press(&self, button: usize) -> Outcome {
        match button {
            CANCEL => Outcome::Cancel,
            b if b + 1 == self.buttons() => Outcome::Go,
            _ => Outcome::Other,
        }
    }

    /// Handle a key: `sym` is the key's own symbol.
    pub(crate) fn key(&mut self, sym: Keysym) -> Option<Outcome> {
        match sym {
            Keysym::Escape => return Some(Outcome::Cancel),
            Keysym::Return | Keysym::KP_Enter => return Some(self.press(self.selected)),
            Keysym::Left | Keysym::KP_Left | Keysym::ISO_Left_Tab => {
                self.selected = (self.selected + self.buttons() - 1) % self.buttons();
            }
            Keysym::Right | Keysym::KP_Right | Keysym::Tab => {
                self.selected = (self.selected + 1) % self.buttons();
            }
            _ => {}
        }
        None
    }
}

/// What a confirm dialog about closing `card`, whose pane runs, says: its
/// title and the line under it.
fn close_question(card: &AgentView) -> (String, String) {
    let title = format!("Close \u{201c}{}\u{201d}?", card.heading());
    let body = match (&card.key, card.status) {
        (AgentKey::Test(_), _) => "It is still running: closing its pane stops it",
        (_, AgentStatus::Blocked) => {
            "It waits for you in the middle of a run: closing its pane stops it"
        }
        (_, AgentStatus::Working) => "It is working: closing its pane stops it",
        // Done or idle, it still runs, with all it was told.
        _ => "Its session is still open: closing its pane ends it",
    };
    (title, body.to_owned())
}

/// What a confirm dialog about dismissing a Checks group's `total` checks,
/// of which `running` still run, says: its title and the line under it.
fn dismiss_checks_question(total: usize, running: &[String]) -> (String, String) {
    let title = match total {
        1 => "Dismiss the check?".to_owned(),
        n => format!("Dismiss all {n} checks?"),
    };
    let body = match running {
        [one] => format!("\u{201c}{one}\u{201d} is still running: dismissing it closes its pane"),
        _ => format!(
            "{} checks are still running: dismissing them closes their panes",
            running.len()
        ),
    };
    (title, body)
}

/// What the old agent tabs dialog calls the unnamed tab of `card`: its
/// agent and what it was on ("claude · Fix dark mode toggle").
fn unnamed_agent_tab(card: &AgentView) -> String {
    match card.title() {
        Some(on) => format!("{} \u{b7} {on}", card.heading()),
        None => card.heading().to_owned(),
    }
}

/// What a confirm dialog about closing the old agent tabs called `names`
/// says: its title and the lines under it, naming a few.
fn close_old_agents_question(names: &[String]) -> (String, String) {
    const SHOWN: usize = 4;
    let (title, said) = match names.len() {
        1 => (
            "Close 1 old agent tab?".to_owned(),
            "Its agent is done; closing the tab ends its session:",
        ),
        n => (
            format!("Close {n} old agent tabs?"),
            "Their agents are done; closing the tabs ends their sessions:",
        ),
    };
    let mut lines = vec![said.to_owned()];
    lines.extend(names.iter().take(SHOWN).cloned());
    if names.len() > SHOWN {
        lines.push(format!("and {} more", names.len() - SHOWN));
    }
    (title, lines.join("\n"))
}

/// What a confirm dialog about closing a pane where `what` runs says: its
/// title and the line under it.
fn close_pane_question(what: &str) -> (String, String) {
    let title = format!("Close \u{201c}{what}\u{201d}?");
    (
        title,
        "It is still running: closing its pane stops it".to_owned(),
    )
}

/// What a confirm dialog about closing the `what` (`"tab"`,
/// `"workspace"`) called `name`, where `running` runs, says: its title
/// and the line under it.
fn close_many_question(what: &str, name: &str, running: &[String]) -> (String, String) {
    let title = format!("Close the {what} \u{201c}{name}\u{201d}?");
    let body = match running {
        [one] => format!("\u{201c}{one}\u{201d} is still running: closing the {what} stops it"),
        _ => format!(
            "{} commands are still running: closing the {what} stops them",
            running.len()
        ),
    };
    (title, body)
}

/// What a confirm dialog about stopping project `name` says: its title and
/// the line under it, from what runs of it: its `session`, and the `apps`
/// it keeps running.
fn stop_question(name: &str, session: bool, apps: &[String]) -> (String, String) {
    let title = format!("Stop \u{201c}{name}\u{201d}?");
    let body = match (session, apps) {
        (true, []) => "Its terminals and agents stop".to_owned(),
        (true, apps) => format!(
            "Its terminals and agents stop, and {} closes",
            apps.join(", ")
        ),
        (false, apps) => format!("{} closes", apps.join(", ")),
    };
    (title, body)
}

/// What a confirm dialog about forgetting project `name`, which still
/// runs, says: its title and the line under it.
fn forget_question(name: &str) -> (String, String) {
    (
        format!("Forget \u{201c}{name}\u{201d}?"),
        "It still runs: forgetting it stops its terminals, agents and apps".to_owned(),
    )
}

/// What a confirm dialog about stopping `apps`, which project `name`
/// keeps running, says.
fn stop_kept_question(name: &str, apps: &[String]) -> (String, String) {
    let apps = apps.join(", ");
    (
        format!("Stop {apps} for \u{201c}{name}\u{201d}?"),
        format!("{apps} closes, with its windows"),
    )
}

/// What a confirm dialog about closing app `name`, which runs, to import
/// its profile says: its title and the line under it.
fn import_question(name: &str) -> (String, String) {
    (
        format!("Close {name} to import its profile?"),
        format!("{name} quits, its profile comes in, then it starts again"),
    )
}

/// What the dialog finishing feature `title` unshipped says: what becomes of
/// its branch and `worktrees` of them (`removing`: they go, as ticked), and
/// `dirty`, its repositories with uncommitted changes.
pub(crate) fn finish_question(
    title: &str,
    branch: &str,
    (worktrees, removing): (usize, bool),
    dirty: &[String],
) -> (String, String) {
    let those = match worktrees {
        1 => "its worktree",
        _ => "its worktrees",
    };
    let then = if removing { "go" } else { "stay" };
    let mut body = format!("Nothing gets pushed or merged\n{branch} and {those} {then}");
    match dirty {
        [] => {}
        [one] => body.push_str(&format!("\n{one} has uncommitted changes")),
        many => body.push_str(&format!(
            "\n{} repositories have uncommitted changes",
            many.len()
        )),
    }
    (
        format!("Finish \u{201c}{title}\u{201d} without shipping?"),
        body,
    )
}

/// What the Ship sheet for feature `title` on `branch` says: its title,
/// the branch once, and the steps shipping takes, a line each.
pub(crate) fn ship_question(title: &str, branch: &str, steps: &[String]) -> (String, String) {
    // Said once: a step pushing it names it already.
    let from = (!steps.iter().any(|s| s.contains(branch))).then(|| format!("From {branch}:"));
    let body = from
        .into_iter()
        .chain(steps.iter().cloned())
        .collect::<Vec<_>>()
        .join("\n");
    (format!("Ship \u{201c}{title}\u{201d}?"), body)
}

/// The button at `pos`, if any.
fn button_at(layout: &chrome::ConfirmLayout, pos: Point<f64, Logical>) -> Option<usize> {
    layout
        .buttons
        .iter()
        .position(|rect| rect.to_f64().contains(pos))
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct ConfirmPopup;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_old_agent_tabs_names_a_few_of_them() {
        let names: Vec<String> = (1..=6).map(|n| format!("claude \u{b7} {n}")).collect();
        let (title, body) = close_old_agents_question(&names[..1]);
        assert_eq!(title, "Close 1 old agent tab?");
        assert!(body.starts_with("Its agent is done"));
        assert!(body.ends_with("\nclaude \u{b7} 1"));
        let (title, body) = close_old_agents_question(&names);
        assert_eq!(title, "Close 6 old agent tabs?");
        assert_eq!(body.lines().count(), 6);
        assert!(body.ends_with("claude \u{b7} 4\nand 2 more"));
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn a_session_stopping_does_not_run_and_one_checked_runs_as_found() {
        let projects = crate::projects::Store::default();
        let mut life = crate::state::Life::default();
        life.running.insert("a".into(), true);
        life.running.insert("b".into(), false);
        assert!(life.session_runs(&projects, "a"));
        // Seen stopped: asked again, and no such project to ask about.
        assert!(!life.session_runs(&projects, "b"));
        life.stopping.insert("a".into());
        assert!(!life.session_runs(&projects, "a"));
        // Unknown, and no such project to ask about.
        assert!(!life.session_runs(&projects, "c"));
    }

    fn dialog() -> ConfirmDialog {
        ConfirmDialog {
            title: String::new(),
            body: String::new(),
            go: "Close pane",
            then: Then::CloseAgent(AgentKey::Herdr("p1".into())),
            other: None,
            selected: CANCEL,
            hover: None,
        }
    }

    #[test]
    fn enter_cancels_until_the_action_is_picked() {
        let mut d = dialog();
        assert_eq!(d.key(Keysym::Return), Some(Outcome::Cancel));
        assert_eq!(d.key(Keysym::Tab), None);
        assert_eq!(d.key(Keysym::Return), Some(Outcome::Go));
        assert_eq!(d.key(Keysym::Escape), Some(Outcome::Cancel));
    }

    #[test]
    fn a_third_button_sits_between_cancel_and_the_action() {
        let mut d = dialog();
        d.other = Some(("Keep", Then::RaiseInotifyLimit));
        assert_eq!(d.view().labels(), ["Cancel", "Keep", "Close pane"]);
        assert_eq!(d.key(Keysym::Return), Some(Outcome::Cancel));
        assert_eq!(d.key(Keysym::Tab), None);
        assert_eq!(d.key(Keysym::Return), Some(Outcome::Other));
        assert_eq!(d.key(Keysym::Tab), None);
        assert_eq!(d.key(Keysym::Return), Some(Outcome::Go));
        // Round again, and back the other way.
        assert_eq!(d.key(Keysym::Tab), None);
        assert_eq!(d.key(Keysym::Return), Some(Outcome::Cancel));
        assert_eq!(d.key(Keysym::Left), None);
        assert_eq!(d.key(Keysym::Return), Some(Outcome::Go));
    }

    #[test]
    fn the_question_says_what_closing_stops() {
        let mut card = AgentView {
            key: AgentKey::Herdr("p1".into()),
            dir: None,
            status: AgentStatus::Working,
            kind: "claude".into(),
            name: None,
            model: None,
            lines: Vec::new(),
            closable: true,
            subagents: Vec::new(),
            inbox: false,
            test: None,
            icon: crate::agents::icons::AgentIcon::Claude,
            paused: false,
            turn: false,
            check: false,
        };
        let (title, body) = close_question(&card);
        assert_eq!(title, "Close \u{201c}claude\u{201d}?");
        assert!(body.contains("its pane stops it"));
        card.status = AgentStatus::Done;
        assert!(close_question(&card).1.contains("closing its pane ends it"));
        let (title, body) = close_pane_question("npm run dev");
        assert_eq!(title, "Close \u{201c}npm run dev\u{201d}?");
        assert!(body.contains("its pane stops it"));
        // An unnamed tab among old agent tabs: its agent and what it was on.
        assert_eq!(unnamed_agent_tab(&card), "claude");
        card.lines = vec![chrome::AgentLine::Title("Fix dark mode toggle".into())];
        assert_eq!(
            unnamed_agent_tab(&card),
            "claude \u{b7} Fix dark mode toggle"
        );
    }

    #[test]
    fn the_tab_question_names_one_command_and_counts_more() {
        let one = ["npm run dev".to_owned()];
        let (title, body) = close_many_question("tab", "web", &one);
        assert_eq!(title, "Close the tab \u{201c}web\u{201d}?");
        assert_eq!(
            body,
            "\u{201c}npm run dev\u{201d} is still running: closing the tab stops it"
        );
        let two = ["npm run dev".to_owned(), "claude".to_owned()];
        let (title, body) = close_many_question("workspace", "api", &two);
        assert_eq!(title, "Close the workspace \u{201c}api\u{201d}?");
        assert_eq!(
            body,
            "2 commands are still running: closing the workspace stops them"
        );
    }

    #[test]
    fn the_stop_and_forget_questions_say_what_stops() {
        let (title, body) = stop_question("aft", true, &[]);
        assert_eq!(title, "Stop \u{201c}aft\u{201d}?");
        assert_eq!(body, "Its terminals and agents stop");
        let cursor = ["Cursor".to_owned()];
        assert_eq!(
            stop_question("aft", true, &cursor).1,
            "Its terminals and agents stop, and Cursor closes"
        );
        assert_eq!(stop_question("aft", false, &cursor).1, "Cursor closes");
        assert_eq!(forget_question("aft").0, "Forget \u{201c}aft\u{201d}?");
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn the_ship_sheet_lists_the_steps_a_line_each() {
        let steps = [
            "Merge into main".to_owned(),
            "Push main to origin".to_owned(),
        ];
        let (title, body) = ship_question("Bulk export", "feature/bulk-export", &steps);
        assert_eq!(title, "Ship \u{201c}Bulk export\u{201d}?");
        assert_eq!(
            body,
            "From feature/bulk-export:\nMerge into main\nPush main to origin"
        );
        assert_eq!(chrome::confirm_body_lines(&body, (1920, 1080).into()), 3);
        // A step naming the branch says it: no line of its own.
        let steps = ["Push feature/b to origin".to_owned()];
        assert_eq!(
            ship_question("B", "feature/b", &steps).1,
            "Push feature/b to origin"
        );
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn finishing_unshipped_says_what_stays() {
        let (title, body) = finish_question("Bulk export", "feature/bulk", (1, false), &[]);
        assert_eq!(
            title,
            "Finish \u{201c}Bulk export\u{201d} without shipping?"
        );
        assert_eq!(
            body,
            "Nothing gets pushed or merged\nfeature/bulk and its worktree stay"
        );
        let dirty = ["api".to_owned()];
        let (_, body) = finish_question("Bulk export", "feature/bulk", (2, false), &dirty);
        assert_eq!(
            body,
            "Nothing gets pushed or merged\nfeature/bulk and its worktrees stay\n\
             api has uncommitted changes"
        );
        let dirty = ["api".to_owned(), "web".to_owned()];
        let (_, body) = finish_question("Bulk export", "feature/bulk", (2, false), &dirty);
        assert!(body.ends_with("2 repositories have uncommitted changes"));
        let (_, body) = finish_question("Bulk export", "feature/bulk", (1, true), &[]);
        assert!(body.ends_with("feature/bulk and its worktree go"), "{body}");
        assert_eq!(chrome::confirm_body_lines(&body, (1920, 1080).into()), 2);
    }

    #[test]
    fn the_kept_apps_question_names_the_apps_and_the_project() {
        let (title, body) = stop_kept_question("gerdr", &["Cursor".into()]);
        assert_eq!(title, "Stop Cursor for \u{201c}gerdr\u{201d}?");
        assert_eq!(body, "Cursor closes, with its windows");
    }
}
