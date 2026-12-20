//! What a ship run and a squash coming back decide, apart from `Gerdr`:
//! the shell (`gerdr_ship`) saves, says and probes as the outcomes say.

use super::*;

/// The steps of a ship split as they run: the squash (its Squash steps,
/// and the bases that wait for one), the rest through origin, and the
/// repositories whose branch is pushed. A base merged already goes with
/// the rest.
pub(crate) fn split_ship(actions: Vec<Action>) -> (Vec<Action>, Vec<Action>, Vec<String>) {
    let squashing: Vec<String> = (actions.iter())
        .filter_map(|a| match a {
            Action::Squash { repo, .. } => Some(repo.clone()),
            _ => None,
        })
        .collect();
    let (squash, prs): (Vec<Action>, Vec<Action>) = actions.into_iter().partition(|a| match a {
        Action::Squash { .. } => true,
        Action::PushBase { repo, .. } => squashing.contains(repo),
        _ => false,
    });
    let pushed = (prs.iter())
        .filter_map(|a| match a {
            Action::Push { repo } => Some(repo.clone()),
            _ => None,
        })
        .collect();
    (squash, prs, pushed)
}

/// What `Gerdr` says once a ship's steps through origin ran
/// (`Feature::shipped`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Shipped {
    /// It stopped: `why` is logged and kept as its problem.
    Failed { why: String },
    /// Only a base merged already went.
    BasePushed { text: String },
    /// Only a squash: it says so itself, once merged.
    SquashOnly,
    /// Pull requests opened or branches pushed; `done` when Ship ticked.
    Opened { text: String, done: bool },
}

/// What `Gerdr` says once a squash ran (`Feature::squashed`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct SquashEnd {
    /// What a commit hook changed, as toasts: a notice when only layout.
    pub hooked: Vec<(String, bool)>,
    /// Why it stopped, as logged.
    pub failed: Option<String>,
}

impl Feature {
    /// The steps of a ship through origin ran (`ran`, on the code whose
    /// patch-id was `patch`), ending as `result`: what ran and the pull
    /// requests are kept however it ended, and once all are open Ship is
    /// done, unless a squash goes on (`squashing`).
    pub(crate) fn shipped(
        &mut self,
        now: u64,
        patch: Option<&str>,
        squashing: bool,
        pushed: Vec<String>,
        ran: ship::Ran,
        result: Result<Vec<Pr>, (String, Vec<Pr>)>,
    ) -> Shipped {
        // gerdr's own commits (renames, the team's record): the marks on the
        // code before hold after.
        let mut patch = patch.map(str::to_owned);
        for (key, from, to) in &ran.renumbered {
            self.log(
                now,
                format!("Renumbered {from} to {to} in {key}: the base has its number since"),
            );
        }
        if ran.patch.is_some() || !ran.renumbered.is_empty() {
            if let Some(key) = &ran.recorded {
                self.log(
                    now,
                    format!("Its record for the team went on its branch in {key}"),
                );
            }
            if let (Some(from), Some(to)) = (&patch, &ran.patch) {
                self.move_marks(from, to);
                patch = Some(to.clone());
            }
        }
        // What ran is kept, however it ended.
        let bases: Vec<String> = (ran.done.iter())
            .filter(|d| d.step == ShipStep::PushBase)
            .map(|d| d.repo.clone())
            .collect();
        // A review's pull requests (ADR 0032): its fixes on GitHub are its
        // head now, its merges said.
        let mut pulls_said = Vec::new();
        for done in &ran.done {
            let Some(pull) = self.pulls_mut().iter_mut().find(|p| p.repo == done.repo) else {
                continue;
            };
            match (done.step, done.sha.as_deref()) {
                (ShipStep::PushPr, Some(head)) => {
                    let base = pull.base_ref.clone();
                    pull.moved_to(head, &base);
                    // GitHub has it now: no move to update to; its checks
                    // are to read again.
                    if let Some(remote) = pull.remote.as_mut() {
                        head.clone_into(&mut remote.head_sha);
                        remote.checks.clear();
                    }
                    pulls_said.push(format!(
                        "pushed to {} at {}",
                        pull.head_ref,
                        pull.short_head()
                    ));
                }
                (ShipStep::MergePr, _) => {
                    pulls_said.push(format!("merged #{} into {}", pull.number, pull.base_ref));
                }
                _ => {}
            }
        }
        for number in &ran.waiting {
            pulls_said.push(format!(
                "#{number} waits for its checks: Ship merges it once they pass"
            ));
        }
        let on_github = ran.on_github;
        for done in ran.done {
            self.ship_ran(done);
        }
        let title = self.title.clone();
        let (prs, failed) = match result {
            Ok(prs) => (prs, None),
            Err((why, prs)) => (prs, Some(why)),
        };
        let n = prs.len();
        // Those it had open already, the push updated.
        let updated = (prs.iter())
            .filter(|pr| self.shipping.prs.contains(pr))
            .count();
        for pr in prs {
            match self.shipping.prs.iter_mut().find(|p| p.repo == pr.repo) {
                Some(old) => *old = pr,
                None => self.shipping.prs.push(pr),
            }
        }
        if let Some(why) = failed {
            if !pulls_said.is_empty() {
                self.log(now, super::workspace::capitalized(&pulls_said.join("; ")));
            }
            self.log(now, format!("Shipping stopped: {why}"));
            self.shipping.problem = Some(feature::ShipProblem {
                at: now,
                why: why.clone(),
                on_github,
            });
            return Shipped::Failed { why };
        }
        // Only a review's pull requests: what went to them says it all.
        if n == 0 && pushed.is_empty() && bases.is_empty() && !pulls_said.is_empty() {
            let text = format!("\u{201c}{title}\u{201d}: {}", pulls_said.join("; "));
            self.log(now, super::workspace::capitalized(&pulls_said.join("; ")));
            return Shipped::Opened { text, done: false };
        }
        if n == 0 && pushed.is_empty() && !bases.is_empty() {
            let text = format!(
                "Pushed the base of {} for \u{201c}{title}\u{201d}",
                bases.join(", ")
            );
            self.log(now, text.clone());
            return Shipped::BasePushed { text };
        }
        if n == 0 && pushed.is_empty() {
            return Shipped::SquashOnly;
        }
        let mut text = match n {
            0 => format!("Pushed {} for \u{201c}{title}\u{201d}", pushed.join(", ")),
            _ => opened_text(&title, n - updated, updated),
        };
        if !pulls_said.is_empty() {
            text = format!("{text}; {}", pulls_said.join("; "));
        }
        // Those pushed before stay pushed.
        for key in pushed {
            if !self.shipping.pushed.contains(&key) {
                self.shipping.pushed.push(key);
            }
        }
        self.log(now, text.clone());
        // A pull request's review is done once finished (ADR 0032).
        let done = !squashing
            && self.pull().is_none()
            && self.status == Status::Open
            && self.current() == Some(Stage::Ship);
        if done {
            self.tick(now, "gerdr", patch.as_deref());
        }
        Shipped::Opened { text, done }
    }

    /// The squash of its `squash` steps ran as `done`: all of it, done once
    /// its branches read as merged, its bases to push marked; or it stopped
    /// at a repository, those squashed before kept as merged.
    pub(crate) fn squashed(
        &mut self,
        now: u64,
        squash: &[Action],
        done: ship::Squashed,
    ) -> SquashEnd {
        for (key, _) in &done.went {
            self.log(now, format!("Squashed into the base of {key}"));
        }
        for (key, from, to) in &done.renumbered {
            self.log(
                now,
                format!("Renumbered {from} to {to} in {key}: the base has its number since"),
            );
        }
        // A commit hook changed what went in: said, as the squash then
        // isn't what Verify and the reviews saw.
        let title = self.title.clone();
        let mut hooked = Vec::new();
        for (key, h) in &done.hooked {
            let text = hooked_text(key, h);
            self.log(now, text.clone());
            hooked.push((format!("\u{201c}{title}\u{201d}: {text}"), h.layout));
        }
        let Some((key, why)) = done.failed else {
            self.shipping.squash_at = Some(now);
            self.shipping.squash_repos = done.went.iter().map(|(key, _)| key.clone()).collect();
            self.shipping.squash_shas = done.went.into_iter().collect();
            self.shipping.push_base = (squash.iter())
                .filter_map(|a| match a {
                    Action::PushBase { repo, .. } => Some(repo.clone()),
                    _ => None,
                })
                .collect();
            return SquashEnd {
                hooked,
                failed: None,
            };
        };
        // Those squashed stay so: shipping again pushes their bases, if
        // ticked, and squashes the rest.
        for (repo, sha) in done.went {
            self.ship_ran(feature::ShipDone {
                at: now,
                repo,
                step: ShipStep::Merge,
                sha: Some(sha),
                url: None,
                undone: None,
            });
        }
        let text = format!("Couldn't squash \u{201c}{title}\u{201d} into the base of {key}: {why}");
        self.log(now, text.clone());
        self.shipping.problem = Some(feature::ShipProblem {
            at: now,
            why: format!("Couldn't squash into the base of {key}: {why}"),
            on_github: false,
        });
        SquashEnd {
            hooked,
            failed: Some(text),
        }
    }
}

pub(super) fn hooked_text(key: &str, hooked: &ship::Hooked) -> String {
    let n = match hooked.files.len() {
        1 => "1 file".to_owned(),
        n => format!("{n} files"),
    };
    match hooked.layout {
        true => format!(
            "A commit hook reformatted {n} of the squash into {key}: only spacing, line breaks, commas and semicolons"
        ),
        false => format!(
            "A commit hook changed {n} of the squash into {key} beyond layout: what went in isn't what was checked; look at {}",
            hooked.files.first().map_or("", String::as_str)
        ),
    }
}

impl Feature {
    /// Finish it at Ship, every ticked step ran (`unshipped`: with nothing
    /// shipped, noted on its mark): what `Gerdr` says, or none unless it is
    /// open at Ship.
    pub(crate) fn finish_ship(&mut self, now: u64, unshipped: bool) -> Option<String> {
        if self.status != Status::Open || self.current() != Some(Stage::Ship) {
            return None;
        }
        self.tick(now, "you", None);
        let title = &self.title;
        if !unshipped {
            let text = format!("\u{201c}{title}\u{201d} is shipped: every step ticked ran");
            self.log(now, "Shipped: every step ticked ran");
            return Some(text);
        }
        let text = format!("\u{201c}{title}\u{201d} finished without shipping");
        if let Some(mark) = self.marks.get_mut(&Stage::Ship) {
            mark.note = FINISHED_UNSHIPPED.to_owned();
        }
        self.log(now, FINISHED_UNSHIPPED);
        Some(text)
    }

    /// The tick removing the worktrees holds only as long as what is ticked
    /// merges everything, as `check` read it: whether it went.
    pub(crate) fn settle_ship_plan(&mut self, check: &ship::ShipCheck) -> bool {
        let went = self.ship_plan.remove_worktrees && !ship::removable(self, check);
        if went {
            self.ship_plan.remove_worktrees = false;
        }
        went
    }

    /// Flip the Afterwards tick `after`, as `check` read what merges: why
    /// not, if it can't.
    pub(crate) fn tick_ship_after(
        &mut self,
        after: ShipAfter,
        check: Option<&ship::ShipCheck>,
    ) -> Result<(), &'static str> {
        let removable = check.is_some_and(|c| ship::removable(self, c));
        let removing = removable && self.ship_plan.remove_worktrees;
        match after {
            ShipAfter::Remove if !removable => Err(ONLY_ONCE_MERGING),
            ShipAfter::Remove => {
                self.ship_plan.remove_worktrees = !removing;
                Ok(())
            }
        }
    }
}

/// The lines the Ship confirm lists for `asked`: its steps, what follows
/// (`running`: what stops in its workspace) and that no retro is had when
/// the worktrees go with `retro_on`; and whether a squash is among them.
pub(super) fn ship_steps(
    feature: &Feature,
    asked: &Asked,
    check: Option<&ship::ShipCheck>,
    running: Option<&[String]>,
    retro_on: bool,
) -> (Vec<String>, bool) {
    let (branch, remote) = (feature.branch(), feature.push_branch());
    let mut repos: Vec<&str> = (asked.actions.iter())
        .map(ship::action_repo)
        .filter(|r| !r.is_empty())
        .collect();
    repos.dedup();
    let one = repos.len() <= 1;
    let mut steps: Vec<String> = (asked.actions.iter())
        .map(|a| match a {
            ship::Action::Push { .. } => a.label(&remote, one),
            _ => a.label(&branch, one),
        })
        .collect();
    // A review's Ship ends nothing: its Finish does (ADR 0032).
    let removing = check.is_some_and(|c| ship::removable(feature, c)) && feature.pull().is_none();
    steps.extend(ship_after_line(feature, removing, running).filter(|_| feature.pull().is_none()));
    let no_retro = removing && feature.ship_plan.remove_worktrees && retro_on;
    steps.extend(no_retro.then(|| NO_RETRO.to_owned()));
    let squashes = (asked.actions.iter()).any(|a| matches!(a, Action::Squash { .. }));
    (steps, squashes)
}
