//! The Ship page: its checks, steps and log.

use super::*;

/// What Ship asks for, given the latest `probe`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ShipAsk {
    /// No check yet.
    Checking,
    /// What stops it: the toast's text.
    Blocked(String),
    /// No step is ticked: it can finish, leaving these with uncommitted
    /// changes.
    Finish(Vec<String>),
    /// Every step ticked ran already.
    AllRan,
    Ready(Asked),
}

/// What `feature`'s ticks ask, as the latest `probe` found it, while Ship is
/// its stage.
pub(super) fn ship_planned(feature: &Feature, probe: Option<&Probe>) -> Option<Planned> {
    let check = probe?.ship.as_ref()?;
    Some(ship::plan_actions(feature, check))
}

/// What shipping `feature` asks for, given the latest `probe`.
pub(super) fn ship_ask(feature: &Feature, probe: Option<&Probe>) -> ShipAsk {
    let title = feature.title.as_str();
    let Some(probe) = probe else {
        return ShipAsk::Checking;
    };
    let Some(planned) = ship_planned(feature, Some(probe)) else {
        return match &probe.reading {
            Err(why) => ShipAsk::Blocked(blocked_text(&[read_blocker(why)])),
            Ok(_) => ShipAsk::Checking,
        };
    };
    if planned.nothing && feature.status == Status::Done {
        return ShipAsk::Blocked(format!("Nothing ticked to ship in \u{201c}{title}\u{201d}"));
    }
    if planned.nothing {
        let dirty = probe
            .reading
            .as_ref()
            .map_or(Vec::new(), |r| r.dirty.clone());
        return ShipAsk::Finish(dirty);
    }
    if !planned.blockers.is_empty() {
        return ShipAsk::Blocked(blocked_text(&planned.blockers));
    }
    // An agent works on its conflicts or fixes: what it ships is theirs.
    if let Some(line) = resolving_line(feature) {
        return ShipAsk::Blocked(blocked_text(&[line.text]));
    }
    if planned.all_done {
        return ShipAsk::AllRan;
    }
    ShipAsk::Ready(Asked {
        actions: planned.actions,
        patch: probe.reading.as_ref().ok().map(|r| r.patch.clone()),
    })
}

/// What a feature's code that couldn't be read says in the Ship check.
fn read_blocker(why: &str) -> String {
    format!("Couldn't read the code: {why}")
}

/// The warning when a feature can't ship for `blockers`: the first, and how
/// many more. Its page names the feature.
fn blocked_text(blockers: &[String]) -> String {
    let first = blockers.first().map_or("", String::as_str);
    // What to do comes first: a toast cuts its end off.
    let first = match first.rsplit_once(": pull ") {
        Some((why, pull)) => format!("pull {pull} ({why})"),
        None => first.to_owned(),
    };
    match blockers.len() {
        0 | 1 => format!("Can't ship yet: {first}"),
        n => format!("Can't ship yet: {first}, and {} more", n - 1),
    }
}

/// The warning when the code of `title` changed, its marks from `stage`
/// on gone: it names the cause, as the page it shows over may say otherwise.
pub(super) fn changed_text(title: &str, stage: Stage) -> String {
    format!(
        "The code of \u{201c}{title}\u{201d} changed since it was checked: back to {}",
        stage.label()
    )
}

/// The success toast once the pull requests of `title` are open:
/// `opened` new ones, and `updated` ones it had open already, which the
/// push updated.
pub(super) fn opened_text(title: &str, opened: usize, updated: usize) -> String {
    let what = |n: usize| {
        if n == 1 {
            "pull request"
        } else {
            "pull requests"
        }
    };
    let title = format!("\u{201c}{title}\u{201d}");
    match (opened, updated) {
        (n, 0) => format!("Opened {n} {} for {title}", what(n)),
        (0, n) => format!("Updated {n} {} for {title}", what(n)),
        (o, u) => format!("Opened {o} and updated {u} {} for {title}", what(o + u)),
    }
}

/// `lines` as the panel has room for: past `MAX_CHECK_LINES`, the first
/// ones and how many more, in `tone`.
pub(super) fn capped(lines: Vec<CheckLine>, tone: CheckTone) -> Vec<CheckLine> {
    if lines.len() <= MAX_CHECK_LINES {
        return lines;
    }
    let more = lines.len() - (MAX_CHECK_LINES - 1);
    let mut lines = lines;
    lines.truncate(MAX_CHECK_LINES - 1);
    lines.push(CheckLine {
        text: format!("and {more} more"),
        tone,
    });
    lines
}

/// The Ship check while it runs the first time.
pub(super) const SHIP_CHECKING: &str = "Checking the worktrees and fetching origin\u{2026}";

/// The Ship check the panel shows under the Ship row of `feature`, from
/// the latest `probe`: only while Ship is its current stage. `shipping`:
/// its pull requests are being opened now.
pub(super) fn check_lines(
    feature: &Feature,
    probe: Option<&Probe>,
    shipping: bool,
    now: u64,
) -> Vec<CheckLine> {
    if !feature.ships() {
        return Vec::new();
    }
    let line = |text: String, tone| CheckLine { text, tone };
    if shipping {
        return vec![line("shipping\u{2026}".into(), CheckTone::Note)];
    }
    if let Some(at) = feature
        .shipping
        .squash_at
        .filter(|_| feature.squash_going())
    {
        let when = crate::sys::clock::ago(now, at);
        let text = format!("Squash started {when}: done once it is merged");
        return vec![line(text, CheckTone::Note)];
    }
    let check = probe.and_then(|p| p.ship.as_ref());
    let Some(check) = check else {
        return match probe.map(|p| &p.reading) {
            Some(Err(why)) => vec![line(read_blocker(why), CheckTone::Blocker)],
            _ => vec![line(SHIP_CHECKING.into(), CheckTone::Note)],
        };
    };
    let planned = ship::plan_actions(feature, check);
    // Failing first, each saying its way out; then the named checks passed.
    let passed = (feature.status == Status::Open)
        .then(|| passed_checks(feature, check, probe))
        .flatten();
    let resolving = resolving_line(feature);
    // Origin's base has new commits that conflict, so a pull request
    // would, and so would its base once pulled: said beside any blocker
    // too, as the cards' Fix and Plan offer them either way.
    let conflicted: Vec<(&ship::RepoCheck, &ship::BaseState)> = (check.repos.iter())
        .filter(|_| !planned.nothing && !planned.all_done)
        .filter(|repo| !repo.merged)
        .filter_map(|repo| Some((repo, probe?.bases.get(&repo.key)?)))
        .filter(|(_, state)| !state.conflicts.is_empty())
        .collect();
    let conflicts: Vec<CheckLine> = (conflicted.iter())
        .map(|(repo, state)| {
            let new = match state.behind {
                1 => "a new commit that conflicts: take it in first".to_owned(),
                n => format!("{n} new commits that conflict: take them in first"),
            };
            line(
                format!("{}: {} has {new}", repo.key, state.onto),
                CheckTone::Blocker,
            )
        })
        .collect();
    // Its squash conflicting in the very files its base's line names says
    // the same again: taking the base in settles both.
    let said = |why: &String| {
        (conflicted.iter()).any(|(repo, state)| {
            *why == ship::squash_conflicts(&repo.key, &repo.base, &state.conflicts)
        })
    };
    if !planned.blockers.is_empty() {
        let lines = (planned.blockers.iter())
            .filter(|b| !said(b))
            .map(|b| line(b.clone(), CheckTone::Failed))
            .chain(match conflicts.is_empty() {
                true => resolving.into_iter().collect(),
                false => conflicts,
            })
            .collect();
        let mut lines = capped(lines, CheckTone::Failed);
        lines.extend(passed);
        return lines;
    }
    let more = feature.status == Status::Done;
    let waits = pr_wait(feature, probe).filter(|_| more);
    let first = match (planned.nothing, planned.all_done, more) {
        _ if let Some(resolving) = &resolving => resolving.clone(),
        _ if let Some(waits) = &waits => {
            let mut text = waits.clone();
            if let Some(first) = text.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            line(text, CheckTone::Note)
        }
        (true, _, false) => line(NOTHING_TICKED.into(), CheckTone::Note),
        // Merged here with its push unticked: not shipped as far as origin knows.
        (_, _, true) if !local_bases(feature, check).is_empty() => line(
            format!(
                "Merged here only, not on origin: {}",
                local_bases(feature, check).join(", ")
            ),
            CheckTone::Blocker,
        ),
        // Its pull requests merged on GitHub: that is what shipped means.
        (_, _, true) if !feature.shipping.prs.is_empty() && planned.steps() == 0 => {
            line(MERGED_DONE.into(), CheckTone::Ready)
        }
        (true, _, true) => line(TICK_MORE.into(), CheckTone::Note),
        (false, true, false) if feature.pull().is_some() => {
            line(REVIEW_ALL_RAN.into(), CheckTone::Ready)
        }
        (false, true, false) => line(ALL_RAN.into(), CheckTone::Ready),
        (false, true, true) => line(ALL_RAN_DONE.into(), CheckTone::Note),
        (false, false, false) => line("Ready to ship".into(), CheckTone::Ready),
        (false, false, true) => line(steps_left(planned.steps()), CheckTone::Ready),
    };
    let first: Vec<CheckLine> = match conflicts.is_empty() {
        true => vec![first],
        false => conflicts,
    };
    let notes = check.notes.iter().map(|n| line(n.clone(), CheckTone::Note));
    let passed = passed.filter(|_| resolving.is_none());
    // Shipped, what comes next: the end of its life, said plainly.
    // A base only here isn't the end: pushing it is next, its card says.
    let ended = (planned.nothing || planned.all_done) && local_bases(feature, check).is_empty();
    let next = (more && ended).then(|| {
        let what = worktrees_words(feature);
        let text = match waits {
            Some(_) => format!("Next: once it merges, Remove {what} in the header"),
            None => format!("Next: Remove {what} in the header; Restore brings them back"),
        };
        line(text, CheckTone::Note)
    });
    let head: Vec<CheckLine> = first.into_iter().chain(next).collect();
    let at = head.len();
    let mut lines = capped(head.into_iter().chain(notes).collect(), CheckTone::Note);
    if let Some(passed) = passed {
        lines.insert(at.min(lines.len()), passed);
    }
    lines
}

/// The named checks `feature` passes before it ships, on one line ("checks
/// passed \u{b7} review done \u{b7} base current \u{b7} no conflicts"), as
/// `check` and `probe` read it; none when it passes none of them. Those it
/// fails say so on lines of their own, above it.
fn passed_checks(
    feature: &Feature,
    check: &ship::ShipCheck,
    probe: Option<&Probe>,
) -> Option<CheckLine> {
    let stale = check
        .blockers
        .iter()
        .any(|b| b.starts_with("Code changed since"));
    let bases = probe.map(|p| &p.bases);
    let open = (feature.review.as_ref()).map_or(0, |r| r.open());
    let reviews = [Stage::AiReview, Stage::CodeReview, Stage::ManualTest];
    let current = !check.repos.is_empty()
        && check.repos.iter().all(|r| {
            r.merged
                || (!r.pulls_base()
                    && bases
                        .and_then(|b| b.get(&r.key))
                        .is_some_and(|b| b.behind == 0))
        });
    let clean = feature.shipping.resolving.is_none()
        && check.repos.iter().all(|r| {
            !(r.no_merge.as_deref()).is_some_and(|why| why.contains(" conflicts in "))
                && (bases.and_then(|b| b.get(&r.key))).is_none_or(|b| b.conflicts.is_empty())
        });
    let named = [
        (feature.is_done(Stage::Verify) && !stale, "checks passed"),
        (
            reviews.iter().all(|s| feature.is_done(*s)) && open == 0 && !stale,
            "review done",
        ),
        (current, "base current"),
        (clean, "no conflicts"),
    ];
    let ok: Vec<&str> = named
        .iter()
        .filter(|(ok, _)| *ok)
        .map(|(_, w)| *w)
        .collect();
    (!ok.is_empty()).then(|| CheckLine {
        text: format!("\u{2713} {}", ok.join(" \u{b7} ")),
        tone: CheckTone::Ready,
    })
}

/// What the Ship check says while an agent takes on `feature`'s conflicts
/// with its base, or a fix round Ship asked for is open: Ship waits for it,
/// or it would ship without what they change.
fn resolving_line(feature: &Feature) -> Option<CheckLine> {
    if let Some(round) = feature.fix_round.as_ref() {
        return Some(CheckLine {
            text: format!(
                "Fix round {} takes on the {}: Ship waits for it",
                round.n, round.what
            ),
            tone: CheckTone::Note,
        });
    }
    let r = feature.shipping.resolving.as_ref()?;
    let doing = match r.planning {
        true => "plans how to resolve",
        false => "resolves",
    };
    Some(CheckLine {
        text: format!(
            "{}: {} {doing} the conflicts with {}: Ship waits for it",
            r.names(),
            r.agent,
            r.onto()
        ),
        tone: CheckTone::Note,
    })
}

/// How the CI of each base shipping pushed lately stands, a line each, as
/// `probe` last read it: "api: main at 3f9c2a1 \u{b7} failed: test". Its
/// buttons, to run what failed again, come with it (`ship_base_actions`).
pub(super) fn base_ci_lines(probe: Option<&Probe>) -> Vec<CheckLine> {
    let read = probe.and_then(|p| p.base_ci.as_ref());
    (read.into_iter().flatten())
        .map(|(key, ci)| {
            let sha: String = ci.sha.chars().take(7).collect();
            let at = format!("{key}: {} at {sha}", ci.base);
            let checks = match &ci.checks {
                Ok(checks) => checks,
                Err(why) => {
                    let text = format!("{at} \u{b7} couldn't read its CI: {why}");
                    return line(text, CheckTone::Note);
                }
            };
            let of = |state| checks.iter().filter(move |c| c.state == state);
            let failed: Vec<&str> = of(crate::github::ci::CiState::Failed)
                .map(|c| c.name.as_str())
                .collect();
            let (running, passed) = (
                of(crate::github::ci::CiState::Running).count(),
                of(crate::github::ci::CiState::Passed).count(),
            );
            let (said, tone) = match () {
                _ if !failed.is_empty() => {
                    (format!("failed: {}", failed.join(", ")), CheckTone::Failed)
                }
                _ if running > 0 => (
                    format!("{} running", count_of(running, "check", "checks")),
                    CheckTone::Note,
                ),
                _ if passed > 0 => (
                    format!("{} passed", count_of(passed, "check", "checks")),
                    CheckTone::Ready,
                ),
                _ => ("no GitHub Actions run on it".to_owned(), CheckTone::Note),
            };
            line(format!("{at} \u{b7} {said}"), tone)
        })
        .collect()
}

/// What a shipped `feature` waits for while its pull requests are open on
/// GitHub, not merged yet, as `probe` last read them: "pull request open,
/// not merged yet". None once they all merged, or with none.
pub(super) fn pr_wait(feature: &Feature, probe: Option<&Probe>) -> Option<String> {
    let prs = &feature.shipping.prs;
    if prs.is_empty() {
        return None;
    }
    let merged = prs.iter().filter(|pr| pr_merged(probe, &pr.repo)).count();
    match (prs.len(), merged) {
        (n, m) if m == n => None,
        (1, _) => Some("pull request open, not merged yet".to_owned()),
        (n, 0) => Some(format!("{n} pull requests open, not merged yet")),
        (n, m) => Some(format!("{m} of {n} pull requests merged; the rest open")),
    }
}

/// What Ship's mark and the history say of a feature finished unshipped.
pub(super) const FINISHED_UNSHIPPED: &str = "Finished without shipping";

/// What the Ship check says with no step ticked.
pub(super) const NOTHING_TICKED: &str = "No step ticked: Finish ends it without shipping";

/// What it says once a shipped feature's pull requests all merged.
const MERGED_DONE: &str = "Merged on GitHub: shipped";

/// What it says of a shipped feature with no step ticked.
const TICK_MORE: &str = "Shipped: tick a step to ship more";

/// What it says when every step ticked ran already, before Ship is done.
const ALL_RAN: &str = "Every step ticked ran: Ship marks it shipped";

/// What a review's says then of its own repositories: Finish, not Ship,
/// ends it (ADR 0032).
const REVIEW_ALL_RAN: &str = "Every step ticked ran: Finish ends the review";

/// And once it is.
const ALL_RAN_DONE: &str = "Shipped: every step ticked ran";

/// What a Ship card says when a step of its can't run: the step says why.
const HELD_UP: &str = "can't run yet";

/// "1 step", "3 steps".
pub(super) fn steps_word(n: usize) -> String {
    match n {
        1 => "1 step".to_owned(),
        n => format!("{n} steps"),
    }
}

/// What it says of a shipped feature with `n` steps ticked left to run.
fn steps_left(n: usize) -> String {
    match n {
        1 => "Shipped: 1 step ticked to run".to_owned(),
        n => format!("Shipped: {n} steps ticked to run"),
    }
}

/// The Ship page's rows the keyboard and pointer reach, in the order they
/// show: none unless its ticks can still change, that is, with Ship the
/// current stage and no squash under way.
pub(super) fn ship_rows(feature: &Feature, probe: Option<&Probe>) -> Vec<ShipRow> {
    let check = probe.and_then(|p| p.ship.as_ref());
    let Some(check) = check.filter(|c| !c.unread && feature.ships() && !feature.squash_going())
    else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    // A review's pull requests first: their fixes to push, their merges
    // (ADR 0032).
    let open = feature.status == Status::Open;
    for pull in check.pulls.iter().filter(|_| open) {
        rows.extend(
            [ShipStep::PushPr, ShipStep::MergePr]
                .into_iter()
                .filter(|step| pull.offers(*step))
                .map(|step| ShipRow::Step {
                    repo: pull.key.clone(),
                    step,
                }),
        );
    }
    // A merged repository has nothing left to choose: but its base to push.
    // Nor has one shipped through its pull request: it went that way.
    for repo in &check.repos {
        let route = ship::repo_plan(feature, repo).route;
        let went = feature.status == Status::Done
            && feature.ship_done(&repo.key, ShipStep::OpenPr).is_some();
        if !repo.merged && !went {
            rows.push(ShipRow::Route {
                repo: repo.key.clone(),
                route,
            });
        }
        rows.extend(
            (route.steps().iter())
                .filter(|step| ship_step_open(feature, repo, **step))
                .map(|step| ShipRow::Step {
                    repo: repo.key.clone(),
                    step: *step,
                }),
        );
    }
    // Once shipped, what followed it is past. A review without its own
    // repositories keeps its worktrees: Finish asks what follows.
    if open && (feature.pull().is_none() || !check.repos.is_empty()) {
        rows.push(ShipRow::After(ShipAfter::Remove));
    }
    rows
}

/// The rows of reviewed pull request `pull` on Ship's page (ADR 0032): its
/// fixes to push and its merge, ticked or run; `at` numbers them.
fn pull_step_rows(
    feature: &Feature,
    pull: &ship::PullCheck,
    at: impl Fn(&ShipRow) -> Option<usize>,
    now: u64,
) -> Vec<chrome::ShipStepRow> {
    let plan = ship::pull_plan(feature, pull);
    let n = pull.number;
    let ci = (feature.pull_of(&pull.key))
        .and_then(|p| p.ci())
        .map(|ci| ci.verdict());
    let mut out = Vec::new();
    for step in [ShipStep::PushPr, ShipStep::MergePr] {
        let wanted = ShipRow::Step {
            repo: pull.key.clone(),
            step,
        };
        // What went to GitHub says so, and that it stays.
        let ran = feature
            .ship_done(&pull.key, step)
            .filter(|_| !pull.offers(step));
        if let Some(done) = ran {
            let label = match step {
                ShipStep::PushPr => format!("Pushed the fixes of #{n} to {}", pull.head_ref),
                _ => format!("Merged #{n} into {} on GitHub", pull.base_ref),
            };
            let when = ran_when(&done, now);
            out.push(chrome::ShipStepRow {
                row: 0,
                label,
                detail: Some(line(
                    format!("{when} \u{b7} on GitHub: no undo"),
                    CheckTone::Note,
                )),
                ticked: true,
                off: false,
                done: true,
                bare: false,
                button: None,
            });
            continue;
        }
        let Some(row) = at(&wanted) else {
            continue;
        };
        let ticked = plan.ticked(step);
        let why = pull.why_not(step);
        let detail = match (why, step, ci) {
            (Some(why), ..) => Some(line(why.to_owned(), CheckTone::Blocker)),
            (None, ShipStep::MergePr, _) if !ticked => None,
            (None, ShipStep::MergePr, _) if pull.ahead && plan.ticked(ShipStep::PushPr) => {
                Some(line(
                    "After the push: its checks run again first if GitHub asks for them",
                    CheckTone::Note,
                ))
            }
            (None, ShipStep::MergePr, Some(feature::pr::Verdict::Running)) => Some(line(
                "Its checks run: GitHub may hold it until they pass, then Ship merges it",
                CheckTone::Note,
            )),
            (None, ShipStep::MergePr, Some(feature::pr::Verdict::Failed)) => {
                Some(line("Its checks failed on GitHub", CheckTone::Failed))
            }
            _ => None,
        };
        let label = match step {
            ShipStep::PushPr => format!("Push the fixes of #{n} to {}", pull.head_ref),
            _ => format!("Merge #{n} into {} on GitHub", pull.base_ref),
        };
        out.push(chrome::ShipStepRow {
            row,
            label,
            detail,
            ticked,
            off: why.is_some(),
            done: false,
            bare: false,
            button: None,
        });
    }
    out
}

/// The bases of `feature`'s repositories, as `check` read them, that hold
/// its squash here only, their push unticked: "dev of api".
pub(super) fn local_bases(feature: &Feature, check: &ship::ShipCheck) -> Vec<String> {
    (check.repos.iter())
        .filter(|r| r.merged && ship_step_open(feature, r, ShipStep::PushBase))
        .filter(|r| !ship::repo_plan(feature, r).ticked(ShipStep::PushBase))
        .map(|r| format!("{} of {}", r.base, r.key))
        .collect()
}

/// Whether `step` of `repo` can still be ticked: it didn't run, and its
/// repository isn't merged, but for pushing its base after its squash,
/// while origin's base lacks commits of it (pushed by hand, it doesn't).
pub(super) fn ship_step_open(feature: &Feature, repo: &ship::RepoCheck, step: ShipStep) -> bool {
    if ship::step_done(feature, repo, step).is_some() {
        return false;
    }
    let squashed = feature.ship_done(&repo.key, ShipStep::Merge).is_some();
    !repo.merged || (step == ShipStep::PushBase && squashed && repo.unpushed != Some(0))
}

/// What repository `repo`'s card says under its name: "12 commits \u{b7}
/// +420 \u{2212}80 \u{b7} into main".
fn ship_repo_meta(repo: &ship::RepoCheck, stat: Option<feature::page::Stat>) -> String {
    let commits = match repo.commits {
        1 => "1 commit".to_owned(),
        n => format!("{n} commits"),
    };
    let stat = stat.map_or(String::new(), |stat| {
        format!(" \u{b7} +{} \u{2212}{}", stat.added, stat.removed)
    });
    format!("{commits}{stat} \u{b7} into {}", repo.base)
}

/// When a step ran and what it sent, for its row: "2h ago \u{b7} a1b2c3d".
fn ran_when(done: &feature::ShipDone, now: u64) -> String {
    let when = (done.at > 0).then(|| crate::sys::clock::ago(now, done.at));
    let sha = (done.sha.as_deref()).map(|sha| sha.chars().take(7).collect::<String>());
    let url = done.url.as_deref().map(pr_tail);
    let parts: Vec<String> = when.into_iter().chain(sha).chain(url).collect();
    parts.join(" \u{b7} ")
}

/// The checks failing on a pull request, by name, for its card: "failed:
/// test, lint".
fn failed_line(state: &ship::PrState) -> Option<CheckLine> {
    let names: Vec<&str> = (state.failed_checks().into_iter())
        .map(|c| c.name.as_str())
        .collect();
    (!names.is_empty()).then(|| line(format!("failed: {}", names.join(", ")), CheckTone::Failed))
}

/// How repository `repo`'s card stands: its dot and words.
fn ship_card_state(
    feature: &Feature,
    repo: &ship::RepoCheck,
    shipping: bool,
    pr_state: Option<&Result<ship::PrState, String>>,
) -> (Dot, CheckLine) {
    let plan = ship::repo_plan(feature, repo);
    let squashing = feature.squash_going() && feature.shipping.squash_repos.contains(&repo.key);
    if repo.merged {
        let base = &repo.base;
        let left = ship_step_open(feature, repo, ShipStep::PushBase);
        return match (left, plan.ticked(ShipStep::PushBase)) {
            (true, true) => (
                Dot::Idle,
                line(format!("merged into {base}: push it"), CheckTone::Note),
            ),
            // Its push unticked: "merged" alone reads as shipped.
            (true, false) => (
                Dot::Blocked,
                line(
                    format!("merged into {base} here only: not on origin"),
                    CheckTone::Blocker,
                ),
            ),
            (false, _) => (
                Dot::Done,
                line(format!("merged into {base}"), CheckTone::Ready),
            ),
        };
    }
    if squashing {
        let text = "squash under way in a tab: done once merged";
        return (Dot::Working, line(text, CheckTone::Note));
    }
    let open: Vec<ShipStep> = (plan.steps().into_iter())
        .filter(|step| ship_step_open(feature, repo, *step))
        .collect();
    if shipping && !open.is_empty() {
        return (Dot::Working, line("shipping\u{2026}", CheckTone::Note));
    }
    // Its step says why.
    if open.iter().any(|step| repo.why_not(*step).is_some()) {
        return (Dot::Blocked, line(HELD_UP, CheckTone::Blocker));
    }
    let pr = feature.ship_done(&repo.key, ShipStep::OpenPr).is_some();
    let pushed = feature.ship_done(&repo.key, ShipStep::Push).is_some();
    // Its pull request as GitHub has it, once read.
    if let (0, Some(Ok(state))) = (open.len(), pr_state) {
        let text = format!("pull request {}", state.words());
        return match state.state.as_str() {
            "MERGED" => (Dot::Done, line(text, CheckTone::Ready)),
            "CLOSED" => (Dot::Unknown, line(text, CheckTone::Note)),
            _ if state.failed > 0 || state.mergeable == "CONFLICTING" => {
                (Dot::Failed, line(text, CheckTone::Failed))
            }
            _ if state.running > 0 => (Dot::Working, line(text, CheckTone::Note)),
            _ if state.review == "CHANGES_REQUESTED" => {
                (Dot::Blocked, line(text, CheckTone::Blocker))
            }
            _ => (Dot::Done, line(text, CheckTone::Ready)),
        };
    }
    if let (0, Some(Err(why))) = (open.len(), pr_state) {
        let text = format!("pull request open; couldn't read it on GitHub: {why}");
        return (Dot::Unknown, line(text, CheckTone::Note));
    }
    match (open.len(), plan.route) {
        (0, _) if pr => (Dot::Done, line("pull request open", CheckTone::Ready)),
        (0, _) if pushed => (Dot::Done, line("pushed", CheckTone::Ready)),
        (0, Route::Nothing) => (Dot::Idle, line("stays as it is", CheckTone::Note)),
        (0, _) => (Dot::Idle, line("no step ticked", CheckTone::Note)),
        (1, _) => (Dot::Idle, line("1 step to run", CheckTone::Note)),
        (n, _) => (
            Dot::Idle,
            line(format!("{n} steps to run"), CheckTone::Note),
        ),
    }
}

/// The row of `step` of `repo` on the Ship page.
fn ship_step_row(
    feature: &Feature,
    repo: &ship::RepoCheck,
    step: ShipStep,
    row: usize,
    (actions, now): (&[(PageButton, PanelOutcome)], u64),
) -> chrome::ShipStepRow {
    let plan = ship::repo_plan(feature, repo);
    let base = &repo.base;
    let branch = feature.push_branch();
    // What ran says so, and when; it is no tick box any more.
    let ran = ship::step_done(feature, repo, step).or_else(|| {
        (step == ShipStep::Merge && repo.merged).then(|| feature::ShipDone {
            at: 0,
            repo: repo.key.clone(),
            step,
            sha: None,
            url: None,
            undone: None,
        })
    });
    let ran = ran.filter(|_| !ship_step_open(feature, repo, step));
    // Undoing it, while it can be: also once it is to run again, as a
    // branch that moved since its push still has that push on origin.
    let undo = (actions.iter()).position(|(_, o)| {
        matches!(o, PanelOutcome::UndoShip(r, s) if *r == repo.key && feature::same_step(*s, step))
    });
    if let Some(done) = ran {
        let label = match step {
            ShipStep::Push | ShipStep::PushBranch => format!("Pushed {branch} to origin"),
            ShipStep::OpenPr => format!("Opened a pull request into {base}"),
            ShipStep::Merge => format!("Merged into {base}"),
            ShipStep::PushBase => format!("Pushed {base} to origin"),
            // A review's pull requests' rows are `pull_step_row`'s.
            ShipStep::PushPr | ShipStep::MergePr => String::new(),
        };
        let when = ran_when(&done, now);
        // What can't be undone says so.
        let when = match (undo, step) {
            (None, ShipStep::PushBase) if !when.is_empty() => {
                format!("{when} \u{b7} on origin: no undo")
            }
            _ => when,
        };
        return chrome::ShipStepRow {
            row,
            label,
            detail: (!when.is_empty()).then(|| line(when, CheckTone::Note)),
            ticked: true,
            off: false,
            done: true,
            bare: false,
            button: undo,
        };
    }
    // Merged some other way: what else it would do is past.
    if repo.merged {
        let label = match step {
            ShipStep::PushBase => format!("Push {base} to origin"),
            _ => String::new(),
        };
        return chrome::ShipStepRow {
            row,
            label,
            detail: None,
            ticked: plan.ticked(step),
            off: false,
            done: false,
            bare: false,
            button: None,
        };
    }
    let pushed = feature.ship_done(&repo.key, ShipStep::Push).is_some();
    let label = match step {
        ShipStep::Push | ShipStep::PushBranch if pushed => {
            format!("Push {branch} to origin again: it moved since")
        }
        ShipStep::Push | ShipStep::PushBranch => format!("Push {branch} to origin"),
        ShipStep::OpenPr => match feature.shipping.prs.iter().find(|p| p.repo == repo.key) {
            Some(pr) => format!("Keep its pull request open: {}", pr_tail(&pr.url)),
            None => format!("Open a pull request into {base}"),
        },
        ShipStep::Merge => format!("Merge into {base} in {}", short_folder(&repo.tree)),
        ShipStep::PushBase => format!("Push {base} to origin"),
        ShipStep::PushPr | ShipStep::MergePr => String::new(),
    };
    let why = repo.why_not(step);
    let detail = match (why, step) {
        // The Ship check says why in full: once is enough.
        (Some(_), ShipStep::Merge) if repo.pulls_base() => Some(CheckLine {
            text: format!("Pull {base} first"),
            tone: CheckTone::Blocker,
        }),
        (Some(why), _) => Some(CheckLine {
            text: why.to_owned(),
            tone: CheckTone::Blocker,
        }),
        (None, ShipStep::Merge) => Some(CheckLine {
            text: "Squash; you edit its message when you ship".to_owned(),
            tone: CheckTone::Note,
        }),
        _ => None,
    };
    chrome::ShipStepRow {
        row,
        label,
        detail,
        ticked: plan.ticked(step),
        off: why.is_some(),
        done: false,
        bare: false,
        button: undo,
    }
}

/// Whether probes of `feature` fetch its bases from origin, now and then:
/// at Ship, and during Manual test already, so that once it is done Ship's
/// first check has only this machine's git to read.
pub(super) fn fetches_bases(feature: &Feature) -> bool {
    let testing = feature.status == Status::Open && feature.current() == Some(Stage::ManualTest);
    feature.ships() || testing
}

/// While Ship's first check of `feature` runs (fetching origin can take a
/// while), a card for each repository it touches, its dot blinking: the
/// page shows that it works, and the real cards take their place.
fn checking_cards(feature: &Feature, probe: Option<&Probe>) -> Option<Vec<PageSection>> {
    let checked = probe.is_some_and(|p| p.ship.is_some() || p.reading.is_err());
    if checked || !feature.ships() || feature.squash_going() {
        return None;
    }
    let card = |repo: &feature::Repo| {
        PageSection::ShipGroup(chrome::ShipGroup {
            head: repo.key(),
            caption: false,
            card: Some(chrome::ShipCard {
                dot: Dot::Working,
                state: line("checking\u{2026}", CheckTone::Note),
                meta: CHECKING_META.to_owned(),
                base: None,
                ci: None,
                buttons: Vec::new(),
            }),
            route: None,
            note: None,
            steps: Vec::new(),
            selected: None,
        })
    };
    Some(feature.own_repos().map(card).collect())
}

/// What heads a review's pull requests' rows on Ship's page, and its own
/// repositories' cards (ADR 0032).
pub(super) const PULL_REQUESTS: &str = "Pull requests";
pub(super) const OWN_CHANGES: &str = "Your changes";

/// Under a repository's name while Ship's first check runs.
pub(super) const CHECKING_META: &str = "reading its git status and fetching origin";

/// The Ship page's choices and tick boxes, as `ship_rows` numbers them.
pub(super) fn ship_sections(
    feature: &Feature,
    state: &PanelState,
    actions: &[(PageButton, PanelOutcome)],
    now: u64,
) -> Vec<PageSection> {
    let probe = state.probe;
    let rows = ship_rows(feature, probe);
    // While a pull request it opened waits on GitHub, its card says how it
    // stands, its checks too: what ran is all there is to show then.
    let going = feature.squash_going() || pr_wait(feature, probe).is_some();
    if let Some(cards) = checking_cards(feature, probe) {
        return cards;
    }
    let Some(check) = probe
        .and_then(|p| p.ship.as_ref())
        .filter(|c| !c.unread && (!rows.is_empty() || going))
    else {
        return Vec::new();
    };
    let at = |wanted: &ShipRow| rows.iter().position(|r| r == wanted);
    let mut out = Vec::new();
    let pulls: Vec<chrome::ShipStepRow> = (check.pulls.iter())
        .flat_map(|pull| pull_step_rows(feature, pull, at, now))
        .collect();
    if !pulls.is_empty() {
        out.push(PageSection::ShipGroup(chrome::ShipGroup {
            head: PULL_REQUESTS.to_owned(),
            caption: true,
            card: None,
            route: None,
            note: None,
            steps: pulls,
            selected: None,
        }));
    }
    // A review's own repositories under their own caption.
    if feature.pull().is_some() && !check.repos.is_empty() {
        out.push(PageSection::ShipGroup(chrome::ShipGroup {
            head: OWN_CHANGES.to_owned(),
            caption: true,
            card: None,
            route: None,
            note: None,
            steps: Vec::new(),
            selected: None,
        }));
    }
    for repo in &check.repos {
        let plan = ship::repo_plan(feature, repo);
        let stat = probe.and_then(|p| p.stats.get(&repo.key)).copied();
        // Every step of its way: those that ran, then those to tick. A
        // merged repository shows only what ran, and its base to push.
        let steps = (plan.route.steps().iter())
            .filter_map(|step| {
                let wanted = ShipRow::Step {
                    repo: repo.key.clone(),
                    step: *step,
                };
                let row = at(&wanted).unwrap_or(0);
                let row = ship_step_row(feature, repo, *step, row, (actions, now));
                let shown = row.done || at(&wanted).is_some();
                shown.then_some(row)
            })
            .collect();
        let pr = feature.ship_done(&repo.key, ShipStep::OpenPr);
        let note = match (plan.route, pr.is_some(), repo.merged) {
            (_, _, true) => None,
            (Route::Nothing, false, _) => Some("Nothing gets pushed or merged"),
            (Route::Nothing, true, _) => {
                Some("Nothing gets pushed or merged; its pull request stays open on GitHub")
            }
            (Route::Merge, true, _) => Some("Its pull request stays open on GitHub"),
            _ => None,
        };
        let pr_state = (probe.and_then(|p| p.prs.as_ref())).and_then(|prs| prs.get(&repo.key));
        let (dot, state_line) = ship_card_state(feature, repo, state.shipping, pr_state);
        // Its pull request's failed checks, while its card says they fail.
        let ci = (pr_state.and_then(|s| s.as_ref().ok()))
            .filter(|_| dot == Dot::Failed)
            .and_then(failed_line);
        let open = (pr.clone().and_then(|pr| pr.url)).and_then(|url| {
            (actions.iter()).position(|(_, o)| *o == PanelOutcome::OpenPr(url.clone()))
        });
        // Taking its base in, then its pull request.
        let buttons = (actions.iter().enumerate())
            .filter(|(_, (_, o))| match o {
                PanelOutcome::UpdateBase(r, _)
                | PanelOutcome::PullBase(r)
                | PanelOutcome::PushBase(r)
                | PanelOutcome::FixCi(r, _) => *r == repo.key,
                // A base's runs are the Base CI lines'.
                PanelOutcome::RerunShipCi(r) => *r == repo.key && pr.is_some(),
                // A take on conflicts under way is its agent's card's.
                PanelOutcome::ResolveConflicts(r, _) => {
                    feature.shipping.resolving.is_none() && *r == repo.key
                }
                _ => false,
            })
            .map(|(i, _)| i)
            .chain(open)
            .collect();
        let route_row = at(&ShipRow::Route {
            repo: repo.key.clone(),
            route: plan.route,
        });
        out.push(PageSection::ShipGroup(chrome::ShipGroup {
            head: repo.key.clone(),
            caption: false,
            card: Some(chrome::ShipCard {
                dot,
                state: state_line,
                meta: ship_repo_meta(repo, stat),
                // Its squash waits for the base to be pulled: its step says
                // so, and "up to date" would read as the opposite.
                base: (!repo.merged && !repo.pulls_base())
                    .then(|| ship_base_line(feature, probe, &repo.key))
                    .flatten(),
                ci,
                buttons,
            }),
            route: route_row.map(|row| chrome::ShipRouteRow {
                row,
                on: plan.route.index(),
            }),
            note: note.map(str::to_owned),
            steps,
            selected: None,
        }));
    }
    // Once shipped, what followed is past: the cards are all there is.
    let after = rows.contains(&ShipRow::After(ShipAfter::Remove));
    if feature.status != Status::Open || !after {
        return out;
    }
    let at = |wanted: &ShipRow| at(wanted).unwrap_or(0);
    let removable = ship::removable(feature, check);
    let remove = removable && feature.ship_plan.remove_worktrees;
    let after = |which, label: &str, ticked, why: Option<&str>| chrome::ShipStepRow {
        row: at(&ShipRow::After(which)),
        label: label.to_owned(),
        detail: why.map(|why| CheckLine {
            text: why.to_owned(),
            tone: CheckTone::Note,
        }),
        ticked,
        off: why.is_some(),
        done: false,
        bare: false,
        button: None,
    };
    let remove_label = match feature.touched().count() > 1 {
        true => "Remove the worktrees and branches",
        false => "Remove the worktree and branch",
    };
    out.push(PageSection::ShipGroup(chrome::ShipGroup {
        head: "Afterwards".to_owned(),
        caption: true,
        card: None,
        route: None,
        note: None,
        steps: vec![chrome::ShipStepRow {
            // Not why it can't be: a note on what ticking it costs.
            detail: (remove && state.ctx.retro_offered).then(|| CheckLine {
                text: NO_RETRO.to_owned(),
                tone: CheckTone::Note,
            }),
            ..after(
                ShipAfter::Remove,
                remove_label,
                remove,
                (!removable).then_some(ONLY_ONCE_MERGING),
            )
        }],
        selected: None,
    }));
    out
}

/// Whether ended `feature`'s page offers to close its workspace: shipping
/// leaves it open. What shows the page has its workspace open.
pub(super) fn close_left(feature: &Feature) -> bool {
    feature.status == Status::Done && feature.writer.is_none() && feature.dir.exists()
}

/// The page holding what follows `feature`'s end (Close, Undo): Ship, or
/// the stage it was at when it ended there, as a review can.
pub(super) fn after_stage(feature: &Feature) -> Stage {
    (feature.current())
        .filter(|_| feature.status != Status::Open)
        .unwrap_or(Stage::Ship)
}

/// What followed shipping `feature`, once it is done: when its workspace
/// closed and its worktrees went, and when that was undone; each with its
/// Undo while it can be.
pub(super) fn shipped_after_group(
    feature: &Feature,
    actions: &[(PageButton, PanelOutcome)],
    now: u64,
) -> Option<PageSection> {
    use feature::AfterStep;
    if feature.status == Status::Open {
        return None;
    }
    // Shipping leaves it open: it closes from here.
    let left = close_left(feature).then(|| chrome::ShipStepRow {
        row: 0,
        label: "Close the workspace".to_owned(),
        detail: (feature.shipping.after.is_empty())
            .then(|| line("Shipping left it open".to_owned(), CheckTone::Note)),
        ticked: false,
        off: false,
        done: false,
        bare: true,
        button: (actions.iter()).position(|(_, o)| *o == PanelOutcome::CloseShipped),
    });
    let all = [AfterStep::Close, AfterStep::CloseTabs, AfterStep::Remove];
    let steps: Vec<chrome::ShipStepRow> = all
        .into_iter()
        .filter_map(|step| {
            let done = (feature.shipping.after.iter().rev()).find(|d| d.step == step)?;
            let label = match step {
                AfterStep::Close => "Closed the workspace",
                AfterStep::CloseTabs => "Closed its other tabs",
                AfterStep::Remove if feature.touched().count() > 1 => {
                    "Removed the worktrees and branches"
                }
                AfterStep::Remove => "Removed the worktree and branch",
            };
            let mut when = crate::sys::clock::ago(now, done.at);
            if let Some(at) = done.undone {
                let word = match step {
                    AfterStep::Close | AfterStep::CloseTabs => "reopened",
                    AfterStep::Remove => "restored",
                };
                when = format!("{when} \u{b7} {word} {}", crate::sys::clock::ago(now, at));
            }
            let button = (actions.iter()).position(|(_, o)| *o == PanelOutcome::UndoAfter(step));
            Some(chrome::ShipStepRow {
                row: 0,
                label: label.to_owned(),
                detail: Some(line(when, CheckTone::Note)),
                ticked: true,
                off: false,
                done: true,
                bare: false,
                button,
            })
        })
        .chain(left)
        .collect();
    (!steps.is_empty()).then(|| {
        PageSection::ShipGroup(chrome::ShipGroup {
            head: "Afterwards".to_owned(),
            caption: true,
            card: None,
            route: None,
            note: None,
            steps,
            selected: None,
        })
    })
}

/// What undoing `step` does, for the footer and the button's tooltip.
pub(super) fn after_undo_words(step: feature::AfterStep) -> &'static str {
    match step {
        feature::AfterStep::Close | feature::AfterStep::CloseTabs => "bring back its tabs",
        feature::AfterStep::Remove => "restore the worktrees",
    }
}

/// What the Ship confirm says follows shipping `feature`, as its Afterwards
/// ticks have it (`removable`: what is ticked merges everything): its
/// worktrees going, or its other tabs closing for the retro that starts as
/// it ships, naming what `running` there stops (`None`: no retro starts);
/// none when it is shipped already and ships more, or nothing follows.
pub(super) fn ship_after_line(
    feature: &Feature,
    removable: bool,
    running: Option<&[String]>,
) -> Option<String> {
    if feature.status != Status::Open {
        return None;
    }
    let plan = &feature.ship_plan;
    if plan.remove_worktrees && removable {
        return Some(match feature.touched().count() > 1 {
            true => "Then its worktrees and branches go".to_owned(),
            false => "Then its worktree and branch go".to_owned(),
        });
    }
    let ending = crate::features::workspace::ending_text(true, running?);
    Some(format!("Then {ending}"))
}

/// The one repository whose base is to be pulled when that alone stops
/// shipping `feature`, as `probe` read it: its key, its base, and what stops
/// it in words.
pub(super) fn pull_first_of(
    feature: &Feature,
    probe: Option<&Probe>,
) -> Option<(String, String, String)> {
    let check = probe?.ship.as_ref()?;
    let planned = ship::plan_actions(feature, check);
    let [said] = planned.blockers.as_slice() else {
        return None;
    };
    let repo =
        (check.repos.iter()).find(|r| r.pulls_base() && r.no_merge.as_ref() == Some(said))?;
    Some((repo.key.clone(), repo.base.clone(), said.clone()))
}

/// What Ship asks before pulling `base` of `repo` that holds it up for
/// `said`: its question and body.
pub(super) fn pull_first_words(repo: &str, base: &str, said: &str) -> (String, String) {
    (
        format!("Pull {base} of {repo} first?"),
        format!("{said}\nIt moves on to origin/{base}, only fast-forward"),
    )
}

/// What removing a shipped feature's worktrees costs where its project
/// offers retros: the page that offers it goes with them (ADR 0001).
pub(super) const NO_RETRO: &str = "No retro then: its page goes with them";

/// Why the worktrees can't go with what is ticked.
pub(super) const ONLY_ONCE_MERGING: &str = "Only when every repository merges into its base";

/// The steps `feature`'s shipping ran, newest first: "2h ago \u{b7} api:
/// pushed feature/x \u{b7} a1b2c3d".
pub(super) fn ship_log_lines(feature: &Feature, now: u64) -> Vec<CheckLine> {
    let branch = feature.push_branch();
    let short = |sha: &str| sha.chars().take(7).collect::<String>();
    let steps = (feature.ship_log().into_iter().rev()).map(|done| {
        let base = feature
            .repo(&done.repo)
            .map_or("its base", |r| r.base.as_str());
        let said = format!("{}: {}", done.repo, done.said(&branch, base));
        let when = (done.at > 0).then(|| crate::sys::clock::ago(now, done.at));
        let sha = done.sha.as_deref().map(short);
        let url = done.url.as_deref().map(pr_tail);
        let undone = (done.undone).map(|at| format!("undone {}", crate::sys::clock::ago(now, at)));
        let parts: Vec<String> = (when.into_iter())
            .chain(std::iter::once(said))
            .chain(sha)
            .chain(url)
            .chain(undone)
            .collect();
        (done.at, parts.join(" \u{b7} "))
    });
    // Its updates from the base go in among them, by when.
    let updates = feature.shipping.updates.iter().map(|update| {
        let text = format!(
            "{} \u{b7} {}: {} {} \u{b7} {}",
            crate::sys::clock::ago(now, update.at),
            update.repo,
            update.way.done_word(),
            update.onto,
            short(&update.onto_sha)
        );
        (update.at, text)
    });
    // And what followed it.
    let after = feature.shipping.after.iter().map(|done| {
        let said = match done.step {
            feature::AfterStep::Close => "closed the workspace",
            feature::AfterStep::CloseTabs => "closed its other tabs",
            feature::AfterStep::Remove => "removed the worktrees",
        };
        let undone =
            (done.undone).map(|at| format!(" \u{b7} undone {}", crate::sys::clock::ago(now, at)));
        let text = format!(
            "{} \u{b7} {said}{}",
            crate::sys::clock::ago(now, done.at),
            undone.unwrap_or_default()
        );
        (done.at, text)
    });
    // What followed shipping comes after what it followed, in the same
    // second too.
    let mut all: Vec<(u64, String)> = after.chain(steps).chain(updates).collect();
    all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    (all.into_iter())
        .map(|(_, text)| line(text, CheckTone::Note))
        .collect()
}

/// A time span in words, its two largest units: "45s", "12m", "3h 10m",
/// "2d 4h".
pub(super) fn span_words(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60);
    match (d, h, m) {
        (0, 0, 0) => format!("{secs}s"),
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// "1 commit", "3 commits": `n` of `one`, `many` when not one.
pub(super) fn count_of(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}
