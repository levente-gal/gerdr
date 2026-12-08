//! What Ship changes in a feature's record, made by the flow daemon
//! (`flow::Act::Ship`): the desktop runs the git work and says what came
//! of it; the daemon keeps it.

use serde_json::{Value, json};

use crate::feature::{
    self, AfterDone, AfterStep, BaseUpdate, KeptHead, Pr, Resolving, Route, ShipStep, Stage,
    Status, SummaryRun, manual, pr_submit::Posted, review_import::FindingState, ship,
};
use crate::features::ShipAfter;

/// One change Ship makes to a feature's record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ShipChange {
    /// Repositories were taken out (`to_context`: kept as context): answers
    /// what went (`Removed`).
    ReposRemoved {
        to_context: bool,
        results: Vec<(String, Result<(), String>)>,
    },
    /// Settle what is ticked to follow shipping: removing the worktrees
    /// holds only while what is ticked merges everything, as a route may
    /// have changed since it was ticked.
    Settle,
    /// Finish at Ship, every step ticked having run: answers what to say.
    Finish { unshipped: bool },
    /// The squash of `squash` ran as `done`: answers its end.
    Squashed {
        squash: Vec<ship::Action>,
        done: ship::Squashed,
    },
    /// The steps through origin ran: answers what to say.
    Shipped {
        patch: Option<String>,
        squashing: bool,
        pushed: Vec<String>,
        ran: ship::Ran,
        result: Result<Vec<Pr>, (String, Vec<Pr>)>,
    },
    /// Send `repo` the way `route` says.
    Route { repo: String, route: Route },
    /// Flip tick `step` of `repo`.
    Step { repo: String, step: ShipStep },
    /// Flip what follows shipping: refused with a warning when it can't.
    After { after: ShipAfter },
    /// `workflow.cleanup` failed as `failed` says.
    CleanupFailed { failed: String },
    /// Its worktrees went (`abandon`: abandoned too).
    Removed { abandon: bool },
    /// Steps `undone` were undone, up to `failed`: answers what each was.
    Undone {
        undone: Vec<(String, ShipStep)>,
        failed: Option<String>,
    },
    /// An agent takes on the conflicts, as `what` says.
    Resolving { resolving: Resolving, what: String },
    /// Taking on the conflicts stopped, the merges in `committed` kept:
    /// answers whether it stopped with none kept.
    ResolvingStopped { committed: Vec<String> },
    /// Branches updated from their base, or why not.
    BaseUpdated {
        results: Vec<Result<(BaseUpdate, Option<String>), String>>,
    },
    /// Agent `agent` in `pane` writes summary number `n`.
    SummaryAsked { agent: String, pane: String, n: u32 },
    /// Open a shipped feature at Ship again for a fix, logging `log`:
    /// answers whether it may go to Build.
    OpenForFix { log: String },
    /// Why shipping stopped, or none.
    Problem { why: Option<String> },
    /// A review went to GitHub: the findings `findings` and, `manual`, the
    /// manual test's items with it. Answers what to say.
    Posted {
        findings: Vec<String>,
        manual: bool,
        posted: Posted,
    },
    /// Pull requests by repository moved to these heads: answers what to say.
    PrPushed { heads: Vec<(String, String)> },
    /// Fix the pull requests here (their branches' repositories by key),
    /// or comment again: answers what to say, whether AI review opened
    /// again and whether it goes on.
    FixHere {
        head_repos: Option<Vec<(String, String)>>,
    },
    /// `step` followed shipping, with these tabs and heads.
    AfterRan {
        step: AfterStep,
        tabs: Vec<serde_json::Value>,
        heads: Vec<KeptHead>,
    },
    /// `step` that followed shipping was undone.
    AfterUndid { step: AfterStep },
    /// Its worktrees came back: answers whether it was abandoned, and its
    /// folders.
    Restored,
}

impl crate::Gerdr {
    /// Have the flow daemon make `change` to feature `slug`: its answer.
    pub(crate) fn ship_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: ShipChange,
    ) -> T {
        self.flow_act(
            project,
            slug,
            crate::flow::Act::Ship {
                change: Box::new(change),
            },
        )
    }
}

impl crate::flow::engine::Engine {
    /// Make Ship's `change` to feature `slug`, and save it: its answer.
    pub(crate) fn change_ship(&mut self, project: &str, slug: &str, change: ShipChange) -> Value {
        let check = (self
            .view
            .features
            .probes
            .get(&(project.to_owned(), slug.to_owned())))
        .and_then(|p| p.last.as_ref())
        .and_then(|p| p.ship.clone());
        // Closed for good, its worktrees gone: its record and chats are kept as they are.
        let closes = matches!(change, ShipChange::Removed { abandon: false });
        let criteria = match &change {
            ShipChange::Posted { manual: true, .. } => {
                self.view.load_criteria(project, slug);
                self.view.features.criteria(project, slug).to_vec()
            }
            _ => Vec::new(),
        };
        let refusal = match &change {
            ShipChange::OpenForFix { .. } => {
                let Some(f) = self.feature(project, slug) else {
                    return Value::Null;
                };
                let mut open = f.clone();
                open.untick(Stage::Ship, feature::now());
                (f.status == Status::Done)
                    .then(|| self.fix_round_refusal(&open))
                    .flatten()
            }
            _ => None,
        };
        if let Some(why) = refusal {
            self.show_warning(why);
            return json!(false);
        }
        // A repository's plan starts as the Ship check reads it.
        if let ShipChange::Route { repo, .. } | ShipChange::Step { repo, .. } = &change {
            let Some(plan) = self.view.features.ship_repo_plan(project, slug, repo) else {
                return Value::Null;
            };
            match change {
                ShipChange::Route { route, .. } => plan.route = route,
                ShipChange::Step { step, .. } => plan.toggle(step),
                _ => {}
            }
            self.save_feature(project, slug);
            return json!(true);
        }
        let Some(f) = self.feature_mut(project, slug) else {
            return Value::Null;
        };
        let now = feature::now();
        let out = match change {
            ShipChange::ReposRemoved {
                to_context,
                results,
            } => {
                let removed = f.repos_removed(now, to_context, results);
                let out = json!(removed);
                // None gone, nothing changed.
                if removed.gone.is_empty() {
                    return out;
                }
                out
            }
            ShipChange::Settle => match &check {
                Some(check) if f.settle_ship_plan(check) => json!(true),
                _ => return Value::Null,
            },
            ShipChange::Finish { unshipped } => {
                // Its plan settled first: a route may have changed since it was ticked.
                if let Some(check) = &check {
                    f.settle_ship_plan(check);
                }
                json!(f.finish_ship(now, unshipped))
            }
            ShipChange::Squashed { squash, done } => json!(f.squashed(now, &squash, done)),
            ShipChange::Shipped {
                patch,
                squashing,
                pushed,
                ran,
                result,
            } => json!(f.shipped(now, patch.as_deref(), squashing, pushed, ran, result)),
            ShipChange::Route { .. } | ShipChange::Step { .. } => unreachable!("planned above"),
            ShipChange::After { after } => match f.tick_ship_after(after, check.as_ref()) {
                Ok(()) => json!(true),
                Err(why) => {
                    self.show_warning(why.into());
                    return Value::Null;
                }
            },
            ShipChange::CleanupFailed { failed } => {
                f.log(now, format!("cleanup failed: {failed}"));
                json!(true)
            }
            ShipChange::Removed { abandon } => {
                if abandon {
                    f.status = Status::Abandoned;
                    f.log(now, "abandoned");
                } else {
                    f.log(now, "worktrees removed");
                }
                json!(true)
            }
            ShipChange::Undone { undone, failed } => {
                let branch = f.branch();
                let mut said = Vec::new();
                for (repo, step) in &undone {
                    let base = f.repo(repo).map_or("its base", |r| r.base.as_str());
                    if let Some(what) = (f.ship_done(repo, *step)).map(|d| d.said(&branch, base)) {
                        said.push(format!("{repo}: {what}"));
                    }
                    f.ship_undid(repo, *step, now);
                }
                if !said.is_empty() {
                    f.log(now, format!("Undone: {}", said.join(", ")));
                }
                if let Some(why) = &failed {
                    f.log(now, format!("Undo stopped: {why}"));
                }
                // Nothing it shipped stands any more: it isn't shipped, so Ship is
                // to do again (not once its worktrees went: there is nothing to ship).
                if f.status == Status::Done && !f.shipped_any() && f.dir.exists() {
                    f.untick(Stage::Ship, now);
                }
                json!(said)
            }
            ShipChange::Resolving { resolving, what } => {
                f.shipping.resolving = Some(resolving);
                f.log(now, what);
                json!(true)
            }
            ShipChange::ResolvingStopped { committed } => {
                if !committed.is_empty() {
                    let committed = committed.join(", ");
                    f.log(
                        now,
                        format!(
                            "Conflicts stopped; the merge in {committed} was committed already"
                        ),
                    );
                    json!(false)
                } else {
                    if let Some(r) = f.shipping.resolving.take() {
                        f.log(now, format!("Conflicts in {}: stopped", r.names()));
                    }
                    json!(true)
                }
            }
            ShipChange::BaseUpdated { results } => {
                for result in results {
                    match result {
                        Ok((update, patch)) => f.updated_from_base(update, patch.as_deref(), now),
                        Err(why) => f.log(now, format!("Update from the base stopped: {why}")),
                    }
                }
                json!(true)
            }
            ShipChange::SummaryAsked { agent, pane, n } => {
                f.log(now, format!("Summary asked of {agent}"));
                f.shipping.summary = Some(SummaryRun {
                    at: now,
                    agent,
                    pane: Some(pane),
                    n,
                });
                json!(true)
            }
            ShipChange::OpenForFix { log } => {
                if f.status != Status::Done {
                    return json!(true);
                }
                f.untick(Stage::Ship, now);
                f.log(now, log);
                json!(true)
            }
            ShipChange::Problem { why } => {
                if f.shipping.problem.as_ref().map(|p| &p.why) == why.as_ref() {
                    return Value::Null;
                }
                f.shipping.problem = why.map(|why| feature::ShipProblem { at: now, why });
                json!(true)
            }
            ShipChange::Posted {
                findings,
                manual,
                posted,
            } => {
                for id in &findings {
                    if let Some(found) = (f.review.as_mut())
                        .and_then(|r| r.findings.iter_mut().find(|x| x.id == *id))
                    {
                        found.state = FindingState::Posted;
                    }
                }
                if manual {
                    manual::mark_sent(&mut f.manual, &criteria);
                }
                let number = f.pull_of(&posted.repo).map_or(0, |p| p.number);
                let mut text = format!("Review of #{number} submitted: {}", posted.event.done());
                match (posted.inline, posted.in_body) {
                    (0, 0) => {}
                    (i, 0) => text.push_str(&format!(", {i} on lines")),
                    (0, b) => text.push_str(&format!(", {b} in its text")),
                    (i, b) => text.push_str(&format!(", {i} on lines, {b} in its text")),
                }
                if posted.flattened {
                    text.push_str(" (GitHub refused the lines: all in its text)");
                }
                f.log(now, text.clone());
                f.shipping.reviews.push(posted);
                json!(text)
            }
            ShipChange::PrPushed { heads } => {
                let mut done = Vec::new();
                for (key, head) in heads {
                    let Some(pull) = f.pulls_mut().iter_mut().find(|p| p.repo == key) else {
                        continue;
                    };
                    let base = pull.base_ref.clone();
                    pull.moved_to(&head, &base);
                    let text = format!("Pushed to {} at {}", pull.head_ref, pull.short_head());
                    f.log(now, text.clone());
                    done.push(text);
                }
                let out = json!(done);
                if done.is_empty() {
                    return out;
                }
                out
            }
            ShipChange::FixHere { head_repos } => {
                let on = head_repos.is_some();
                // The switch is the review's: every pull request of someone else's.
                for pull in f.pulls_mut().iter_mut().filter(|p| !p.own()) {
                    pull.fix_here = on;
                    let to = (head_repos.iter().flatten()).find(|(key, _)| *key == pull.repo);
                    if let Some((_, head_repo)) = to {
                        pull.head_repo = head_repo.clone();
                    }
                }
                let Some(pull) = f.pull() else {
                    // Changed all the same: kept.
                    self.save_feature(project, slug);
                    return Value::Null;
                };
                let (number, head_ref) = (pull.number, pull.head_ref.clone());
                if let Some(review) = f.review.as_mut() {
                    review.posts = !on;
                }
                // Findings wanted hold AI review up only while they are fixed here:
                // done, it opens again for them to be sent; at it, it goes on.
                let back = on && f.findings_wait_again(now);
                let goes_on = !on
                    && f.current() == Some(Stage::AiReview)
                    && f.review.as_ref().is_some_and(|r| r.open() == 0);
                let mut text = match on {
                    true => format!(
                        "Fixing #{number} here: its fixes go to an agent, and Push… on Ship sends them to {head_ref}"
                    ),
                    false => {
                        format!(
                            "#{number} is commented on again: what its review wants goes to GitHub"
                        )
                    }
                };
                if back {
                    text.push_str(", and AI review is open again for its findings to fix");
                }
                f.log(now, text.clone());
                json!((text, back, goes_on))
            }
            ShipChange::AfterRan { step, tabs, heads } => {
                f.after_ran(AfterDone {
                    at: now,
                    step,
                    tabs,
                    heads,
                    undone: None,
                });
                json!(true)
            }
            ShipChange::AfterUndid { step } => {
                f.after_undid(step, now);
                f.log(
                    now,
                    match step == AfterStep::CloseTabs {
                        true => "tabs reopened",
                        false => "workspace reopened",
                    },
                );
                json!(true)
            }
            ShipChange::Restored => {
                if f.after_done(AfterStep::Remove).is_none() {
                    return Value::Null;
                }
                f.after_undid(AfterStep::Remove, now);
                // Abandoned, it is open again, as it was.
                let abandoned = f.status == Status::Abandoned;
                if abandoned {
                    f.status = Status::Open;
                }
                f.log(
                    now,
                    match abandoned {
                        true => "restored",
                        false => "worktrees restored",
                    },
                );
                let dirs: Vec<std::path::PathBuf> = (f.folders().into_iter())
                    .map(|(_, dir)| dir.to_path_buf())
                    .collect();
                json!((abandoned, dirs))
            }
        };
        self.save_feature(project, slug);
        if closes {
            self.ai_work_close(project, slug);
        }
        out
    }
}
