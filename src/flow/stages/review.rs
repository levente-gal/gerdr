//! The stage flow of `features::stages::review`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::flow::Done;
use crate::features::stages::review::*;
use crate::{
    feature::{
        self, Stage, Status,
        fix_round::GiveBack,
        review_import::{self, AiReview, CodeRead, Decision, FindingState, SinceReview},
        store,
    },
    features::{
        plural,
        stages::{
            code_check::Refusal,
            code_review::{COMMENTS, decide_first},
            fix::FixStart,
        },
    },
    git::repos::review,
    ui::toast::Level,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

impl crate::flow::engine::Engine {
    /// Whether AI review of feature `slug` may go without its agent, so what
    /// changed since the last review is read first (`review_scope`): a
    /// later review, with no finding left to check. The HEADs it read.
    /// A pull request's too: what only its base brought in is never the
    /// author's to review.
    pub(in crate::flow) fn review_may_skip(
        &self,
        project: &str,
        slug: &str,
    ) -> Option<BTreeMap<String, String>> {
        let feature = self.feature(project, slug)?;
        let review = feature.review.as_ref()?;
        let waits = review.findings.iter().any(|f| f.state.holds_up());
        (!waits && !review.reviewed.is_empty()).then(|| review.reviewed.clone())
    }

    /// Say `text`, with a button for what comes next: nothing is left to
    /// decide of feature `slug`'s AI review. Nothing starts by itself; the
    /// fixes are planned first, as on its page.
    pub(in crate::flow) fn offer_fixes(&mut self, project: &str, slug: &str, text: String) {
        let (project, slug) = (project.to_owned(), slug.to_owned());
        let act = crate::flow::Act::FindingsGo { unplanned: false };
        let button = (
            "Plan fixes".to_owned(),
            crate::flow::button::Button::act(&project, &slug, act),
        );
        self.toast_with(text, Level::Success, Some(button));
    }

    /// Keep a copy of feature `slug`'s Code review comments, for its fix
    /// round to give back: where, if it could be made. A failure says so.
    pub(in crate::flow) fn keep_comments(&mut self, project: &str, slug: &str) -> Option<PathBuf> {
        let data = store::dir(None, project, slug);
        let n = self.feature(project, slug)?.fix_rounds;
        let copy = crate::feature::fix_round::comments_copy(&data, n);
        match std::fs::copy(data.join(COMMENTS), &copy) {
            Ok(_) => Some(copy),
            Err(err) => {
                tracing::warn!("keeping the comments of {project}/{slug}: {err}");
                self.show_warning(format!(
                    "Couldn't keep a copy of the comments: dropping the plan won't bring them back ({err})"
                ));
                None
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// Read off the thread what changed in feature `slug` (`title`) since
    /// its last review, the HEADs `reviewed`, then review it or not
    /// (`review_scope`).
    pub(in crate::flow) fn read_review_scope(
        &mut self,
        project: &str,
        slug: &str,
        title: &str,
        reviewed: BTreeMap<String, String>,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let n = feature.runs.get(&Stage::AiReview).map(|r| r.n);
        let (project, slug, title) = (project.to_owned(), slug.to_owned(), title.to_owned());
        self.feature_work(None, move |_| Done::ReviewScope {
            result: review_import::since_review(&feature, &reviewed),
            project,
            slug,
            title,
            n,
        });
    }

    /// What comes of a change to feature `slug`'s findings, said in `done`,
    /// with `undo` on its toast: nothing left, and AI review is done; nothing
    /// left to decide, and the fixes are offered. An offer has its own button,
    /// so only the toast that says `done` can undo.
    pub(in crate::flow) fn after_decision(
        &mut self,
        project: &str,
        slug: &str,
        done: String,
        undo: Option<crate::flow::button::Button>,
    ) {
        let Some(review) = self.feature(project, slug).and_then(|f| f.review.as_ref()) else {
            return;
        };
        let open = review.open();
        let fix = review.count(FindingState::Fix);
        let undecided = review.count(FindingState::Open);
        let said = |this: &mut Self, done: String, undo: Option<crate::flow::button::Button>| {
            let button = undo.map(|undo| ("Undo".to_owned(), undo));
            this.toast_with(done, Level::Success, button);
        };
        if open == 0 {
            said(self, done, undo);
            return self.read_and_tick(project, slug, Stage::AiReview);
        }
        // On someone else's pull request they wait for the review instead.
        if undecided == 0 && fix > 0 && undo.is_none() && !review.posts {
            return self.offer_fixes(
                project,
                slug,
                format!("All findings decided: {} to fix", plural(fix, "finding")),
            );
        }
        said(self, done, undo);
    }
}

impl crate::flow::engine::Engine {
    /// Start a fresh Build agent with `extra` on feature `slug`, whose Build
    /// stays done (its mark says so): what it fixes sends the feature back
    /// to Build by its commits. Its run goes from its prompt to work like
    /// any other. It is its open or last fix round's own agent from then
    /// on. Whether it started; if not it said why.
    pub(in crate::flow) fn launch_fresh_build(
        &mut self,
        project: &str,
        slug: &str,
        extra: &[(&str, String)],
    ) -> bool {
        if !self.launch_stage_agent(project, slug, Stage::Build, extra) {
            return false;
        }
        if let Some(f) = self.feature_mut(project, slug)
            && let Some(r) = f.runs.get_mut(&Stage::Build)
        {
            let n = r.n;
            if let Some(round) = f.fix_round.as_mut().or(f.last_fix_round.as_mut()) {
                round.trail.build_run = Some(n);
            }
        }
        self.save_feature(project, slug);
        true
    }
}

impl crate::flow::engine::Engine {
    /// What changed in feature `slug` since its last review was read: only
    /// its base (on a pull request too) or only tests (not on one, as the
    /// author's tests are theirs to review), and AI review passes on that
    /// code with no agent, said in the log and a toast; else, or if it
    /// couldn't be read, its agent starts.
    pub(in crate::flow) fn review_scope(
        &mut self,
        project: &str,
        slug: &str,
        title: &str,
        n: Option<u32>,
        result: Result<SinceReview, String>,
    ) {
        // The user may have started a reviewer meanwhile: it has it then.
        let still = self.feature(project, slug).is_some_and(|f| {
            f.status == Status::Open
                && f.current() == Some(Stage::AiReview)
                && f.runs.get(&Stage::AiReview).map(|r| r.n) == n
        });
        if !still || self.review_may_skip(project, slug).is_none() {
            return;
        }
        let pull = self
            .feature(project, slug)
            .is_some_and(|f| f.pull().is_some());
        let (since, why, reopen) = match result {
            Ok(since) if since.base_only() => (
                since,
                "only its base came in since the last review".to_owned(),
                "Reopen it to review anyway",
            ),
            Ok(since) if !pull && since.tests_only() => {
                let files = plural(since.files.len(), "test file");
                let why = format!("only {files} changed since the last review");
                (since, why, "Reopen it to have them reviewed")
            }
            Ok(_) => return self.launch_reviewer(project, slug, title),
            Err(why) => {
                tracing::warn!(
                    "feature {project}/{slug}: what changed since the last review: {why}"
                );
                return self.launch_reviewer(project, slug, title);
            }
        };
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(patch) = (f.marks.get(&Stage::Verify)).and_then(|m| m.patch.clone()) else {
            return self.launch_reviewer(project, slug, title);
        };
        if let Some(review) = f.review.as_mut() {
            review.reviewed = since.heads;
            review.patch = Some(patch.clone());
        }
        f.log(now, format!("AI review skipped: {why}"));
        f.tick(now, "gerdr", Some(&patch));
        self.save_feature(project, slug);
        self.feature_cursor_to_current_of(project, slug);
        self.show_success(format!(
            "AI review of \u{201c}{title}\u{201d} skipped: {why}; {reopen}"
        ));
    }

    /// Take the findings of run `n` of feature `slug`'s AI review, `read`
    /// once its agent left the code as Verify passed it (`judge`). Code
    /// other than Verify's goes back through Build and Verify. AI review
    /// is marked done when no finding holds up, else its gate waits.
    pub(in crate::flow) fn take_review(
        &mut self,
        project: &str,
        slug: &str,
        n: u32,
        read: CodeRead,
    ) -> Result<(), Refusal> {
        let key = (project.to_owned(), slug.to_owned(), Stage::AiReview);
        let Some(feature) = self.feature(project, slug).cloned() else {
            return Ok(());
        };
        let title = feature.title.clone();
        let patch = read.reading.patch.clone();
        let verified = feature
            .marks
            .get(&Stage::Verify)
            .and_then(|m| m.patch.as_deref());
        if verified != Some(patch.as_str()) {
            // Reviewed on other code than Verify passed: that code goes
            // through Build and Verify, and is reviewed again.
            if let Some(f) = self.feature_mut(project, slug) {
                f.log(
                    feature::now(),
                    "AI review not read: the code changed since Verify",
                );
                self.save_feature(project, slug);
            }
            self.watching.start_over(&key);
            self.feature_code_is(project, slug, &patch);
            let still = self
                .feature(project, slug)
                .is_some_and(|f| f.current() == Some(Stage::AiReview));
            if still {
                self.show_warning(format!(
                    "The code of \u{201c}{title}\u{201d} changed since Verify; mark Verify again"
                ));
            }
            return Ok(());
        }
        let raws = match read
            .text
            .clone()
            .and_then(|text| review_import::parse(&text).map_err(|lacks| lacks.join("; ")))
        {
            Ok(raws) => raws,
            Err(why) => {
                let text = format!("Couldn't read AI review's findings: {why}");
                let why = format!("couldn't read {}: {why}", review_import::REVIEW);
                return Err(Refusal::new(why, text));
            }
        };
        let repos: Vec<(String, PathBuf)> = feature
            .touched()
            .map(|r| (r.key(), r.worktree.clone()))
            .collect();
        let now = feature::now();
        let Some(f) = self.feature_mut(project, slug) else {
            return Ok(());
        };
        let posts = f.posts_review();
        let review = f.review.get_or_insert_with(AiReview::default);
        review.posts = posts;
        let got = review_import::import(review, n, raws, &repos, &read.diff);
        // A review of what changed since may not say it again.
        if let Some(danger) = read.text.as_deref().ok().and_then(review_import::danger) {
            review.danger = Some(danger);
        }
        review.reviewed = read.heads.clone();
        review.patch = Some(patch.clone());
        let waiting = waiting_text(&title, review);
        let pane = f.runs.get_mut(&Stage::AiReview).and_then(|r| {
            r.at_gate(now);
            r.pane.clone()
        });
        f.log(
            now,
            format!(
                "AI review run {n} read: {} new, {} raised again, {} fixed",
                got.new, got.again, got.fixed
            ),
        );
        let Some(summary) = waiting else {
            f.tick(now, "gerdr", Some(&patch));
            self.save_feature(project, slug);
            self.watching.start_over(&key);
            self.feature_cursor_to_current_of(project, slug);
            let summary = if got.fixed > 0 {
                format!("AI review of \u{201c}{title}\u{201d}: every finding fixed")
            } else {
                format!("AI review of \u{201c}{title}\u{201d} found nothing to fix")
            };
            self.notify_feature(project, slug, pane, &summary);
            self.show_success(summary);
            return Ok(());
        };
        self.save_feature(project, slug);
        self.notify_feature(project, slug, pane, &summary);
        self.show_warning(summary);
        Ok(())
    }

    /// Start a fix round on `text` (Markdown) of feature `slug`, for its
    /// Build agent: see `feature_fix`. `asked` is the stage sending it, and
    /// `what` names it for the log, the toasts and the prompts: "review
    /// comments", "2 findings". Whether it
    /// started: a refusal says why, and nothing is taken.
    ///
    /// It goes to `prompts/build-<n>-<what>-<k>.md`, and the agent is told
    /// where. Build stays done: the fixes' commits send the feature back to
    /// it, and gerdr reads the code once the agent rests. `again` is how
    /// the user started it, to start it again from (`fix_input`).
    pub(in crate::flow) fn send_to_build(
        &mut self,
        project: &str,
        slug: &str,
        asked: Stage,
        what: &str,
        text: String,
        again: Option<FixStart>,
    ) -> bool {
        self.fix_input(project, slug, what, &text, again)
            .is_some_and(|input| self.start_fix_round(project, slug, asked, what, input))
    }

    /// Where `text` went for a new fix round of feature `slug`: none if a
    /// round can't start now, as is said. Started by the user (`again`), it
    /// can't either while they are asked which agent takes it: their answer
    /// starts it again (`ask_fix_agent`).
    pub(in crate::flow) fn fix_input(
        &mut self,
        project: &str,
        slug: &str,
        what: &str,
        text: &str,
        again: Option<FixStart>,
    ) -> Option<PathBuf> {
        let feature = self.feature(project, slug)?.clone();
        let title = &feature.title;
        if feature.status != Status::Open || !feature.is_done(Stage::Build) {
            self.show_warning(format!(
                "\u{201c}{title}\u{201d} isn't built yet; nothing to send {what} to"
            ));
            return None;
        }
        if let Some(why) = self.fix_round_refusal(&feature) {
            self.show_warning(why);
            return None;
        }
        if let Some(again) = again
            && self.ask_fix_agent(&feature, again)
        {
            return None;
        }
        let data = store::dir(None, project, slug);
        let dir = data.join("prompts");
        let n = feature.runs.get(&Stage::Build).map_or(0, |r| r.n);
        let key = file_key(what);
        let name = (1..)
            .map(|k| format!("build-{n}-{key}-{k}.md"))
            .find(|name| !dir.join(name).exists())
            .unwrap_or_default();
        // Its agent names the criteria its fixes change, from these.
        let mut criteria = crate::features::stages::manual_test::criteria_in(&data);
        criteria.extend(feature::manual::comment_criteria(feature.manual.as_ref()));
        let criteria = feature::manual::criteria_block(&criteria);
        let text = format!("{text}{criteria}");
        match crate::features::stages::agents::write_prompt(&data, &name, &text) {
            Ok(path) => Some(path),
            Err(why) => {
                tracing::warn!("{why}");
                self.show_error(why);
                None
            }
        }
    }
}

impl crate::flow::engine::Engine {
    pub(in crate::flow) fn findings_go(&mut self, project: &str, slug: &str, unplanned: bool) {
        self.drop_fix_toasts(project, slug);
        let Some(f) = self.feature(project, slug) else {
            return;
        };
        let title = f.title.clone();
        if f.status != Status::Open || f.current() != Some(Stage::AiReview) {
            return self.show_warning(format!("\u{201c}{title}\u{201d} isn't at AI review"));
        }
        if f.posts_review() {
            return self.show_warning(
                "On someone else's pull request, findings go to GitHub when you submit the review"
                    .into(),
            );
        }
        let Some(review) = f.review.as_ref() else {
            return self.show_warning(format!("\u{201c}{title}\u{201d} has no findings to fix"));
        };
        let undecided = review.count(FindingState::Open);
        if undecided > 0 {
            return self.show_warning(decide_first(undecided));
        }
        let ids: Vec<String> = (review.findings.iter())
            .filter(|f| f.state == FindingState::Fix)
            .map(|f| f.id.clone())
            .collect();
        let (n, mut text) = review_import::fixes_markdown(review, &title, f.many_repos());
        if n == 0 {
            return self.show_warning(format!("\u{201c}{title}\u{201d} has no findings to fix"));
        }
        let path = store::dir(None, project, slug).join(COMMENTS);
        let own = review::load_file(&path);
        let comments = own.own();
        let mut what = plural(n, "finding");
        if comments > 0 {
            let names = self.projects.names(f);
            let roots: Vec<(PathBuf, String)> = f
                .touched()
                .map(|r| (r.worktree.clone(), names.label(r)))
                .collect();
            text.push_str(&own_comments_markdown(&own, &roots));
            what.push_str(&format!(" and {}", plural(comments, "comment")));
        }
        let again = FixStart::Findings { unplanned };
        let plan = unplanned.then(|| {
            let mut plan = review_import::fixes_plan(review, &title, f.many_repos());
            if comments > 0 {
                let names = self.projects.names(f);
                let label = |root: &Path| {
                    (f.touched().find(|r| r.worktree == root)).map(|r| names.label(r))
                };
                plan.push_str(&review::plan_items(&own, label));
            }
            plan
        });
        let started = match plan {
            Some(plan) => self
                .fix_input(project, slug, &what, &text, Some(again))
                .is_some_and(|input| {
                    self.start_unplanned_fix_round(
                        project,
                        slug,
                        Stage::AiReview,
                        &what,
                        input,
                        &plan,
                    )
                }),
            None => self.send_to_build(project, slug, Stage::AiReview, &what, text, Some(again)),
        };
        if !started {
            return;
        }
        // Sent, so they don't wait for Code review as well.
        let kept = (comments > 0)
            .then(|| self.keep_comments(project, slug))
            .flatten();
        let asked = review_import::asked(
            self.feature(project, slug).and_then(|f| f.review.as_ref()),
            &ids,
        );
        self.fix_round_asked(project, slug, asked);
        self.fix_round_gives_back(
            project,
            slug,
            GiveBack::Findings {
                ids,
                comments: kept,
            },
        );
        if comments > 0 {
            if let Err(err) = review::save_file(&path, &review::Review::default()) {
                tracing::warn!("deleting {}: {err}", path.display());
                self.show_error(format!("Couldn't delete the sent comments: {err}"));
            }
            self.probe_feature(project, slug);
        }
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        if let Some(review) = f.review.as_mut() {
            for finding in &mut review.findings {
                if finding.state == FindingState::Fix {
                    finding.state = FindingState::Sent;
                    finding.made = false;
                    finding.kept = false;
                }
            }
        }
        self.save_feature(project, slug);
        self.findings_sent(project, slug, comments > 0);
        // Not sent: its plan waits on the page, with what was said of why.
        if !unplanned || self.make_unplanned_fixes(project, slug) {
            self.show_build_agent(project, slug);
        }
    }
}

impl crate::flow::engine::Engine {
    /// Make `change` to feature `slug`'s AI review, log and save it: what it
    /// answers (true for a change that answers nothing), null when it can't
    /// be made, and why is said.
    pub(in crate::flow) fn change_review(
        &mut self,
        project: &str,
        slug: &str,
        change: ReviewChange,
    ) -> serde_json::Value {
        use crate::flow::acted::{self, answer};
        use serde_json::json;
        let changed = (|| {
            let f = (self.feature_mut(project, slug)).ok_or("That feature is gone")?;
            let title = f.title.clone();
            if f.status != Status::Open || f.current() != Some(Stage::AiReview) {
                return Err(format!("\u{201c}{title}\u{201d} isn't at AI review"));
            }
            let review = (f.review.as_mut())
                .ok_or_else(|| format!("\u{201c}{title}\u{201d} has no findings read in yet"))?;
            let (what, out) = match change {
                ReviewChange::Decide { id, decision } => {
                    let what = review_import::decide(review, &id, &decision)?;
                    (format!("Finding {id}: {what}"), json!(true))
                }
                ReviewChange::FixAll => {
                    let open: Vec<String> = (review.findings.iter())
                        .filter(|f| f.state == FindingState::Open)
                        .map(|f| f.id.clone())
                        .collect();
                    if open.is_empty() {
                        return Err("No finding left to decide".to_owned());
                    }
                    for id in &open {
                        review_import::decide(review, id, &Decision::Fix)?;
                    }
                    (
                        format!("Marked to fix: {}", open.join(", ")),
                        json!(open.len()),
                    )
                }
                ReviewChange::Note { id, note } => {
                    let what = review_import::set_note(review, &id, &note)?;
                    (format!("Finding {id}: {what}"), answer::<acted::ReviewNote>(true))
                }
                ReviewChange::DeleteOwn { id } => {
                    let gone = review_import::delete_own(review, &id)?;
                    (format!("You deleted comment {id}"), json!(gone))
                }
                ReviewChange::RestoreOwn { at, finding } => {
                    let id = finding.id.clone();
                    review_import::restore_own(review, at, *finding);
                    (format!("You brought back comment {id}"), answer::<acted::ReviewRestoreOwn>(true))
                }
                ReviewChange::Edit { id, fix } => {
                    let what = review_import::edit(review, &id, &fix)?;
                    (format!("Finding {id}: {what}"), answer::<acted::ReviewEdit>(true))
                }
                ReviewChange::EditOwn { id, text } => {
                    let what = review_import::edit_own(review, &id, &text)?;
                    (format!("Your comment {id}: {what}"), answer::<acted::ReviewEditOwn>(true))
                }
                ReviewChange::Add { text } => {
                    let added = review_import::add(review, &text)?;
                    (format!("You added comment {added}"), answer::<acted::ReviewAdd>(Some(added)))
                }
            };
            f.log(feature::now(), what);
            Ok::<_, String>(out)
        })();
        match changed {
            Ok(out) => {
                self.save_feature(project, slug);
                self.feature_findings_changed(project, slug);
                out
            }
            Err(why) => {
                self.show_warning(why);
                serde_json::Value::Null
            }
        }
    }
}
