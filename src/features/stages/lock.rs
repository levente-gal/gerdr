//! A done stage is closed: it can be read, and reopened only while the
//! stage after it has made nothing from it. Once that one has its file, its
//! run or its record, the earlier one is locked until the later one starts
//! over, which moves what it wrote to the archive folder and forgets what it
//! recorded (see `Feature::locked_by`, `artifacts::archive_stage`).
//!
//! The panel and the tabs go by the latest probe (`page::Docs`), a few
//! seconds old; what changes something here reads the files first.

#[cfg(feature = "desktop")]
mod desktop;

use crate::{
    feature::{self, Feature, Stage, Status, artifacts, store},
    features::lock_why,
};

/// What refusing to change locked `stage` of `feature` says: why, and what
/// frees it. The later stage `by` reopens first when it is done, else it
/// starts over.
/// Why `stage` of a pull request's review can't change: its author did
/// it, or its CI, and the review starts after it (`Feature::authors`).
pub(crate) fn authors_stage(feature: &Feature, stage: Stage) -> Option<String> {
    let pull = feature.pull()?;
    if !feature.authors(stage) {
        return None;
    }
    let n = pull.number;
    Some(match stage {
        Stage::Verify => {
            format!("Verify of #{n} is its CI's: fixes here are off, Alt+W turns them on")
        }
        _ => format!(
            "{} is done in #{n} itself: its review starts at {}",
            stage.label(),
            feature::pr::REVIEW_FROM.label()
        ),
    })
}

/// `authors_stage`, for starting `stage`'s agent with what `extra` tells
/// it: the fixes a review asks for are a Build agent's work, though Build
/// was its author's.
pub(crate) fn authors_agent(
    feature: &Feature,
    stage: Stage,
    extra: &[(&str, String)],
) -> Option<String> {
    let fixes = stage == Stage::Build && extra.iter().any(|(key, _)| *key == "fixes");
    authors_stage(feature, stage).filter(|_| !fixes)
}

pub(crate) fn locked_warning(feature: &Feature, stage: Stage, by: Stage) -> String {
    let what = match feature.is_done(by) {
        true => "reopen",
        false => "start",
    };
    let over = if feature.is_done(by) { "" } else { " over" };
    format!(
        "{} is locked: {}; {what} {}{over} first",
        stage.label(),
        lock_why(feature, by),
        by.label(),
    )
}

/// What the dialog before starting `stage` over says goes, `live`: its
/// agent's tab is there.
fn start_over_body(stage: Stage, live: bool) -> String {
    let file = artifacts::name(stage).unwrap_or("Its file");
    let mut body = match stage {
        Stage::Discover | Stage::Plan => format!("{file} moves to the archive folder."),
        Stage::PlanReview => format!(
            "Its suggestions and decisions are forgotten and {file} and {} move to the archive folder.",
            feature::plan_review::FILE
        ),
        Stage::Build => format!("{file} moves to the archive folder. Its commits stay."),
        Stage::Verify => format!(
            "Its run is forgotten and {} moves to the archive folder.",
            feature::verify::EVIDENCE
        ),
        Stage::AiReview => {
            format!(
                "Its findings and decisions are forgotten and {file} moves to the archive folder."
            )
        }
        Stage::CodeReview => {
            "Its viewed files are forgotten and its comments move to the archive folder.".to_owned()
        }
        Stage::ManualTest => "Its test results are forgotten.".to_owned(),
        Stage::Ship => "gerdr forgets its pull requests; they stay open on GitHub.".to_owned(),
    };
    if live {
        body.push_str(" Its agent stops.");
    }
    body
}

/// Why current `stage` of `feature` can't start over now; `busy`: whether
/// work runs for it.
pub(crate) fn start_over_refused(
    feature: Option<&Feature>,
    stage: Stage,
    busy: impl FnOnce() -> bool,
) -> Option<String> {
    let Some(feature) = feature else {
        return Some("That feature is gone".into());
    };
    if feature.status != Status::Open {
        return Some("The feature is closed".into());
    }
    if feature.current() != Some(stage) {
        return Some(format!("{} isn't the current stage", stage.label()));
    }
    // What runs would write its result into the stage started over.
    busy().then(|| format!("{} has work running: wait for it", feature.title))
}

/// Whether `stage`'s chat of `feature` is kept from going on: a later stage
/// locks it by the files `written` says are there, or a pull request's
/// author did the stage. A Build agent that left changes not committed
/// (`dirty`) goes on: committing them changes nothing reviewed.
pub(crate) fn chat_locked(
    feature: &Feature,
    stage: Stage,
    written: impl Fn(Stage) -> bool,
    dirty: bool,
) -> bool {
    let author = authors_stage(feature, stage).is_some();
    !(stage == Stage::Build && dirty) && (author || feature.locked_by(stage, written).is_some())
}

impl crate::flow::view::View {
    /// What starting current `stage` of feature `slug` over asks first, its
    /// agent's tab there (`live`): its title and body; why not, if refused.
    pub(crate) fn start_over_ask(
        &self,
        project: &str,
        slug: &str,
        stage: Stage,
        live: bool,
    ) -> Result<(String, String), String> {
        let busy = || self.feature_busy(project, slug);
        if let Some(why) = start_over_refused(self.feature(project, slug), stage, busy) {
            return Err(why);
        }
        Ok((
            format!("Start {} over?", stage.label()),
            start_over_body(stage, live),
        ))
    }

    /// What refusing to change `stage` of feature `slug` says, when it is
    /// locked.
    pub(crate) fn stage_lock_warning(
        &self,
        project: &str,
        slug: &str,
        stage: Stage,
    ) -> Option<String> {
        let feature = self.feature(project, slug)?;
        if let Some(why) = authors_stage(feature, stage) {
            return Some(why);
        }
        let by = self.stage_locked_by(project, slug, stage)?;
        Some(locked_warning(feature, stage, by))
    }

    /// The later stage that locks done `stage` of feature `slug`, from
    /// what is on disk now.
    fn stage_locked_by(&self, project: &str, slug: &str, stage: Stage) -> Option<Stage> {
        let feature = self.feature(project, slug)?;
        let outputs = artifacts::outputs(&store::dir(None, project, slug));
        feature.locked_by(stage, |s| outputs.contains(&s))
    }
}

/// What reopening done `stage` asks while `next`'s agent runs: its question
/// and body.
pub(crate) fn reopen_words(stage: Stage, next: Stage) -> (String, String) {
    (
        format!("Reopen {}?", stage.label()),
        format!(
            "{}'s agent is running and stops; it has written nothing yet.",
            next.label()
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_says_why_and_what_frees_it() {
        // Discover done; Plan has its file but isn't done.
        let f = crate::features::fixtures::feature("login", Vec::new(), 1);
        assert_eq!(
            locked_warning(&f, Stage::Discover, Stage::Plan),
            "Discover is locked: Plan has plan.md; start Plan over first"
        );
        // Plan done as well: it reopens first.
        let f = crate::features::fixtures::feature("login", Vec::new(), 3);
        assert_eq!(
            locked_warning(&f, Stage::Discover, Stage::Plan),
            "Discover is locked: Plan is done; reopen Plan first"
        );
    }

    #[test]
    fn a_reviews_fixes_start_a_build_agent_though_build_was_its_authors() {
        let mut f = crate::features::fixtures::feature("pr-12", Vec::new(), 4);
        f.kind = feature::Kind::PrReview(vec![feature::pr::PullRef {
            number: 12,
            ..Default::default()
        }]);
        let why = "Build is done in #12 itself: its review starts at AI review";
        assert_eq!(authors_agent(&f, Stage::Build, &[]).as_deref(), Some(why));
        // Someone else's, fixed on GitHub: its CI is its Verify.
        let ci = "Verify of #12 is its CI's: fixes here are off, Alt+W turns them on";
        assert_eq!(authors_stage(&f, Stage::Verify).as_deref(), Some(ci));
        f.pulls_mut()[0].fix_here = true;
        assert_eq!(authors_stage(&f, Stage::Verify), None);
        let fixes = [("fixes", "C1".to_owned())];
        assert_eq!(authors_agent(&f, Stage::Build, &fixes), None);
        assert!(authors_agent(&f, Stage::Plan, &fixes).is_some());
        // A feature of the user's own has no author's stage.
        let own = crate::features::fixtures::feature("login", Vec::new(), 4);
        assert_eq!(authors_agent(&own, Stage::Build, &[]), None);
    }

    #[test]
    fn starting_over_says_what_goes() {
        assert_eq!(
            start_over_body(Stage::Plan, false),
            "plan.md moves to the archive folder."
        );
        assert_eq!(
            start_over_body(Stage::Plan, true),
            "plan.md moves to the archive folder. Its agent stops."
        );
        assert!(start_over_body(Stage::Build, false).contains("Its commits stay"));
        assert!(start_over_body(Stage::Ship, false).contains("stay open on GitHub"));
        // It names each file the start over archives.
        for stage in Stage::ALL {
            let body = start_over_body(stage, false);
            for file in stage.facts().files() {
                assert!(body.contains(file), "{stage:?} doesn't name {file}: {body}");
            }
        }
    }
}
