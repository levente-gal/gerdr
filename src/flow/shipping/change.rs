//! The stage flow of `features::shipping::change`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::shipping::change::*;
use crate::flow::acted::{self, answer};
use serde_json::{Value, json};
use crate::feature::{
    self, AfterDone, AfterStep, Stage, Status, SummaryRun, manual, review_import::FindingState,
};

impl crate::flow::engine::Engine {
    /// Make Ship's `change` to feature `slug`, and save it: its answer.
    pub(in crate::flow) fn change_ship(
        &mut self,
        project: &str,
        slug: &str,
        change: ShipChange,
    ) -> Value {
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
            return answer::<acted::ShipOpenForFix>(false);
        }
        // A repository's plan starts as the Ship check reads it.
        if let ShipChange::Route { repo, .. } | ShipChange::Step { repo, .. } = &change {
            let Some(plan) = self.ship_repo_plan(project, slug, repo) else {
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
                let none = removed.gone.is_empty();
                let out = answer::<acted::ShipReposRemoved>(Some(removed));
                // None gone, nothing changed.
                if none {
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
                answer::<acted::ShipFinish>(f.finish_ship(now, unshipped))
            }
            ShipChange::Squashed { squash, done } => answer::<acted::ShipSquashed>(Some(f.squashed(now, &squash, done))),
            ShipChange::Shipped {
                patch,
                squashing,
                pushed,
                ran,
                result,
            } => answer::<acted::ShipShipped>(Some(f.shipped(now, patch.as_deref(), squashing, pushed, ran, result))),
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
                let branch = f.push_branch();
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
                answer::<acted::ShipUndone>(said)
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
                    answer::<acted::ShipResolvingStopped>(false)
                } else {
                    if let Some(r) = f.shipping.resolving.take() {
                        f.log(now, format!("Conflicts in {}: stopped", r.names()));
                    }
                    answer::<acted::ShipResolvingStopped>(true)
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
                    return answer::<acted::ShipOpenForFix>(true);
                }
                f.untick(Stage::Ship, now);
                f.log(now, log);
                answer::<acted::ShipOpenForFix>(true)
            }
            ShipChange::Problem { why } => {
                if f.shipping.problem.as_ref().map(|p| &p.why) == why.as_ref() {
                    return Value::Null;
                }
                f.shipping.problem = why.map(|why| feature::ShipProblem {
                    at: now,
                    why,
                    on_github: false,
                });
                answer::<acted::ShipProblem>(true)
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
                answer::<acted::ShipPosted>(Some(text))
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
                answer::<acted::ShipFixHere>(Some((text, back, goes_on)))
            }
            ShipChange::AfterRan { step, tabs, heads } => {
                f.after_ran(AfterDone {
                    at: now,
                    step,
                    tabs,
                    heads,
                    undone: None,
                });
                answer::<acted::ShipAfterRan>(true)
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
                answer::<acted::ShipAfterUndid>(true)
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
                answer::<acted::ShipRestored>(Some((abandoned, dirs)))
            }
        };
        self.save_feature(project, slug);
        if closes {
            self.ai_work_close(project, slug);
        }
        out
    }
}
