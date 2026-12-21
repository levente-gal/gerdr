//! The stage flow of `features::stages::manual_test`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::feature::{
    self, Stage, Status,
    manual::{self, Criterion, Verdict},
};
use crate::features::stages::manual_test::*;

impl crate::flow::engine::Engine {
    /// Mark feature `slug`'s manual test passed, from its page: refused,
    /// and why, while a criterion is left or its code isn't read clean.
    pub(in crate::flow) fn manual_passed(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        let title = feature.title.clone();
        if feature.status != Status::Open || feature.current() != Some(Stage::ManualTest) {
            let why = match feature.current() {
                Some(stage) if feature.status == Status::Open => {
                    format!("Mark {} done first", stage.label())
                }
                _ => format!("\u{201c}{title}\u{201d} isn't open"),
            };
            return self.show_warning(why);
        }
        self.view.load_criteria(project, slug);
        let criteria = self.view.features.criteria(project, slug).to_vec();
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let Some(reading) = self.feature_reading(project, slug).cloned() else {
            self.probe_feature(project, slug);
            return self.show_warning(format!(
                "Still reading the code of \u{201c}{title}\u{201d}; try again in a moment"
            ));
        };
        if !reading.dirty.is_empty() {
            return self.show_warning(format!(
                "Commit or drop the uncommitted changes in {} first",
                reading.dirty.join(", ")
            ));
        }
        let rows = rows(
            feature.manual.as_ref(),
            &criteria,
            Some(&reading.patch),
            None,
        );
        // On someone else's pull request what failed goes with the
        // review: only what wasn't tried holds it up.
        let left = match feature.posts_review() {
            true => untried_text(&rows),
            false => left_text(&rows),
        };
        if !left.is_empty() {
            return self.show_warning(format!("Not passed yet: {left}"));
        }
        // Fixes landed while it was tried: the stages after Build go over
        // them again first.
        if feature.unverified.is_some() {
            return self.back_to_verify(project, slug);
        }
        self.read_and_tick(project, slug, Stage::ManualTest);
    }

    /// Send feature `slug`'s failures and comments not sent yet to its Build
    /// agent: through a fix plan, or with none (`unplanned`), the plan gerdr
    /// writes of them waiting as an agent's would until it is told to make
    /// it (see `findings_go`).
    pub(in crate::flow) fn send_manual_fixes(
        &mut self,
        project: &str,
        slug: &str,
        unplanned: bool,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if feature.posts_review() {
            return self.show_warning(
                "On someone else's pull request, failures go to GitHub when you submit the review"
                    .into(),
            );
        }
        let title = feature.title.clone();
        self.view.load_criteria(project, slug);
        let criteria = self.view.features.criteria(project, slug).to_vec();
        let Some(test) = self.feature(project, slug).map(|f| f.manual.clone()) else {
            return;
        };
        let test = test.as_ref();
        let (n, text) = manual::failures_markdown(test, &criteria, &title);
        let asked = manual::asked(test, &criteria);
        let plan = manual::fixes_plan(test, &criteria, &title);
        if n == 0 {
            return self.show_warning(
                "Nothing to send: mark a criterion failed or add an issue first".into(),
            );
        }
        let comments = (criteria.iter())
            .filter(|c| c.comment && asked.iter().any(|a| a.id == c.id))
            .count();
        let what = match (n - comments, comments) {
            (_, 0) => "manual test failures",
            (0, _) => "manual test issues",
            _ => "manual test failures and issues",
        };
        let again = Some(crate::features::stages::fix::FixStart::ManualTest { unplanned });
        let asked_by = Stage::ManualTest;
        let started = match unplanned {
            false => self.send_to_build(project, slug, asked_by, what, text, again),
            true => self
                .fix_input(project, slug, what, &text, again)
                .is_some_and(|input| {
                    self.start_unplanned_fix_round(project, slug, asked_by, what, input, &plan)
                }),
        };
        if !started {
            return;
        }
        self.change_manual(project, slug, ManualChange::Sent { asked });
        tracing::info!("sent {n} {what} of {project}/{slug} to Build");
        if !unplanned || self.make_unplanned_fixes(project, slug) {
            self.show_build_agent(project, slug);
        }
    }

    /// Criterion `id` of feature `slug`, as its brief and comments say now.
    fn criterion(&mut self, project: &str, slug: &str, id: &str) -> Option<Criterion> {
        self.view.load_criteria(project, slug);
        (self.view.features.criteria(project, slug).iter())
            .find(|c| c.id == id)
            .cloned()
    }

    /// Make `change` to feature `slug`'s manual test and save it: what it
    /// answers.
    pub(in crate::flow) fn change_manual(
        &mut self,
        project: &str,
        slug: &str,
        change: ManualChange,
    ) -> serde_json::Value {
        use crate::flow::acted::{self, answer};
        use serde_json::{Value, json};
        let mut change = change;
        // Sent with none (a web client reads no code): the code as last read.
        if let ManualChange::Mark { patch, .. }
        | ManualChange::AddComment { patch, .. }
        | ManualChange::EditComment { patch, .. } = &mut change
            && patch.is_empty()
        {
            match self.feature_reading(project, slug) {
                Some(reading) => patch.clone_from(&reading.patch),
                None => {
                    let title = (self.feature(project, slug)).map_or("", |f| f.title.as_str());
                    let text = format!(
                        "Still reading the code of \u{201c}{title}\u{201d}; try again in a moment"
                    );
                    self.show_warning(text);
                    self.probe_feature(project, slug);
                    return Value::Null;
                }
            }
        }
        let gone = |e: &mut Self, id: &str| {
            tracing::warn!("criterion {id} of {project}/{slug} gone: not changed");
            e.show_warning(format!("{id} changed in the brief: try again"));
            Value::Null
        };
        let criterion = match &change {
            ManualChange::Mark { id, .. } | ManualChange::AddShots { id, .. } => {
                match self.criterion(project, slug, id) {
                    Some(c) => Some(c),
                    None => return gone(self, id),
                }
            }
            _ => None,
        };
        let criteria = match &change {
            ManualChange::Sent { .. } => {
                self.view.load_criteria(project, slug);
                self.view.features.criteria(project, slug).to_vec()
            }
            _ => Vec::new(),
        };
        let Some(f) = self.feature_mut(project, slug) else {
            return Value::Null;
        };
        let now = feature::now();
        let test = &mut f.manual;
        let (out, comments) = match change {
            ManualChange::Mark { patch, note, .. } => {
                let c = criterion.as_ref().expect("looked up above");
                let passed =
                    manual::check(test.as_ref(), c).is_some_and(|k| k.state == Verdict::Pass);
                match note {
                    Some(note) => manual::set(test, c, &patch, Verdict::Fail, &note, now),
                    // A comment done is open again, not untried.
                    None if passed && c.comment => {
                        manual::set(test, c, &patch, Verdict::Fail, "", now)
                    }
                    None if passed => _ = manual::clear(test, &c.id),
                    None => manual::set(test, c, &patch, Verdict::Pass, "", now),
                }
                (Value::Null, false)
            }
            ManualChange::Clear { id } => {
                if !manual::clear(test, &id) {
                    // Cleared already, as another client may have: said, so
                    // the press stops there.
                    self.show_warning(format!("{id} has no mark to clear"));
                    return json!(false);
                }
                (Value::Null, false)
            }
            ManualChange::AddShots { shots, .. } => {
                let c = criterion.as_ref().expect("looked up above");
                if !manual::add_shots(test, c, &shots) {
                    return answer::<acted::ManualAddShots>(false);
                }
                (answer::<acted::ManualAddShots>(true), false)
            }
            ManualChange::Place { id, place, shot } => {
                if !manual::set_place(test, &id, place) {
                    tracing::warn!("comment {id} of {project}/{slug} gone: its place isn't kept");
                }
                let c = manual::comment_criteria(test.as_ref())
                    .into_iter()
                    .find(|c| c.id == id);
                if let (Some(name), Some(c)) = (shot, c)
                    && !manual::add_shots(test, &c, std::slice::from_ref(&name))
                {
                    tracing::warn!("screenshot {name} of {project}/{slug} kept on no comment {id}");
                }
                (Value::Null, false)
            }
            ManualChange::Sent { asked } => {
                let checks = manual::mark_sent(test, &criteria);
                let back = crate::feature::fix_round::GiveBack::Manual { checks };
                self.fix_round_gives_back(project, slug, back);
                self.fix_round_asked(project, slug, asked);
                (Value::Null, false)
            }
            ManualChange::AddComment { text, patch } => {
                (answer::<acted::ManualAddComment>(Some(manual::add_comment(test, &text, &patch, now))), true)
            }
            ManualChange::EditComment { id, text, patch } => {
                match manual::edit_comment(test, &id, &text, &patch, now) {
                    Some(was) => (answer::<acted::ManualEditComment>(Some(was)), true),
                    None => return Value::Null,
                }
            }
            ManualChange::DeleteComment { id } => match manual::delete_comment(test, &id) {
                Some(removed) => (answer::<acted::ManualDeleteComment>(Some(removed)), true),
                None => return Value::Null,
            },
            ManualChange::RestoreComment { removed } => {
                if !manual::restore_comment(test, *removed) {
                    return answer::<acted::ManualRestoreComment>(false);
                }
                (answer::<acted::ManualRestoreComment>(true), true)
            }
        };
        self.save_feature(project, slug);
        if comments {
            self.view.load_criteria(project, slug);
        }
        out
    }
}
