//! What each stage is, in one row per stage (`Stage::facts`): its agent and
//! file, what else its start over archives, what it records on the feature,
//! its page's items, and whether it runs somewhere. The surfaces that ask
//! these things read the row; their wording stays with them.
//!
//! A retro is not a stage (ADR 0001), so it has no row.

use super::{
    Feature, Stage,
    agents::{FINAL_PLAN, Needs},
    review_items::ItemOf,
};

/// What a stage records on the feature, apart from its files: what makes
/// it have output (`Feature::has_output`) and what its start over forgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Record {
    /// Plan review's run, once its suggestions are read.
    PlanReview,
    /// Verify's run.
    Verify,
    /// AI review's findings.
    Review,
    /// Code review's viewed files.
    Viewed,
    /// Manual test's results.
    Manual,
    /// Ship's pull requests and plan.
    Shipping,
}

impl Record {
    /// What it is, as "Plan review has …" says it.
    pub fn noun(self) -> &'static str {
        match self {
            Self::PlanReview => "its suggestions",
            Self::Verify => "a run",
            Self::Review => "its review",
            Self::Viewed => "viewed files",
            Self::Manual => "results",
            Self::Shipping => "pull requests",
        }
    }
}

/// A stage's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageFacts {
    /// What it needs of its agent, its own file among it; `None` for a
    /// stage no agent runs.
    pub agent: Option<Needs>,
    /// The files its start over archives besides its own.
    pub archived: &'static [&'static str],
    /// What it records on the feature, if anything.
    pub record: Option<Record>,
    /// The kind of item its page has as cards.
    pub items: ItemOf,
    /// Its page is a review's, laid out by `features::review_page`.
    pub reviews: bool,
    /// Its agent starts by asking the user something, and waits:
    /// Discover's first message is its question (`assets/prompts/discover.md`).
    pub asks_first: bool,
    /// What it runs can go on another machine: its agent, for Verify its
    /// checks, for Manual test its sandbox.
    pub placed: bool,
}

impl StageFacts {
    /// Its own file, if any: `brief.md`, `plan.md`.
    pub fn file(&self) -> Option<&'static str> {
        self.agent?.artifact
    }

    /// The files its start over archives: its own first.
    pub fn files(self) -> impl Iterator<Item = &'static str> {
        self.file().into_iter().chain(self.archived.iter().copied())
    }
}

/// A row with nothing in it, for the others to fill.
const NONE: StageFacts = StageFacts {
    agent: None,
    archived: &[],
    record: None,
    items: ItemOf::Finding,
    reviews: false,
    asks_first: false,
    placed: false,
};

/// A row for a stage whose agent writes `file` from `template`.
const fn agent(read_only: bool, file: &'static str, template: &'static str) -> StageFacts {
    StageFacts {
        agent: Some(Needs {
            read_only,
            artifact: Some(file),
            template,
        }),
        placed: true,
        ..NONE
    }
}

impl Stage {
    /// Its row.
    pub fn facts(self) -> StageFacts {
        match self {
            Self::Discover => StageFacts {
                asks_first: true,
                ..agent(false, "brief.md", "discover")
            },
            Self::Plan => agent(true, "plan.md", "plan"),
            // Its own file is the final plan: what is reviewed, approved and
            // read by Build. `run_needs` says what its reviewer writes first.
            Self::PlanReview => StageFacts {
                archived: &[super::plan_review::FILE],
                record: Some(Record::PlanReview),
                items: ItemOf::Suggestion,
                reviews: true,
                ..agent(true, FINAL_PLAN, "plan-final")
            },
            Self::Build => agent(false, "build.md", "build"),
            Self::Verify => StageFacts {
                archived: &[super::verify::EVIDENCE],
                record: Some(Record::Verify),
                placed: true,
                ..NONE
            },
            Self::AiReview => StageFacts {
                record: Some(Record::Review),
                reviews: true,
                ..agent(true, super::review_import::REVIEW, "ai-review")
            },
            Self::CodeReview => StageFacts {
                record: Some(Record::Viewed),
                ..NONE
            },
            Self::ManualTest => StageFacts {
                record: Some(Record::Manual),
                placed: true,
                ..NONE
            },
            Self::Ship => StageFacts {
                record: Some(Record::Shipping),
                ..NONE
            },
        }
    }

    /// Its name in files and the index: `discover`, `ai-review`.
    pub fn key(self) -> String {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::String(s)) => s,
            _ => self.label().to_lowercase().replace(' ', "-"),
        }
    }
}

impl Feature {
    /// Whether it holds `record`.
    pub fn holds(&self, record: Record) -> bool {
        match record {
            Record::PlanReview => self.plan_review.as_ref().is_some_and(|r| r.stamp.is_some()),
            Record::Verify => self.verify.is_some(),
            Record::Review => self.review.is_some(),
            Record::Viewed => !self.viewed.is_empty(),
            Record::Manual => self.manual.is_some(),
            Record::Shipping => !self.shipping.is_empty(),
        }
    }

    /// Forget `record`, as a start over does.
    pub fn forget(&mut self, record: Record) {
        match record {
            Record::PlanReview => self.plan_review = None,
            Record::Verify => self.verify = None,
            Record::Review => self.review = None,
            Record::Viewed => self.viewed = super::viewed::Viewed::default(),
            Record::Manual => self.manual = None,
            Record::Shipping => {
                self.shipping = super::Shipping::default();
                self.ship_plan = super::ShipPlan::default();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_stage_has_its_row() {
        let file = |s: Stage| s.facts().file();
        assert_eq!(file(Stage::Discover), Some("brief.md"));
        assert_eq!(file(Stage::PlanReview), Some(FINAL_PLAN));
        assert_eq!(file(Stage::Verify), None);
        let archived: Vec<_> = Stage::Verify.facts().files().collect();
        assert_eq!(archived, ["evidence.md"]);
        let plan_review: Vec<_> = Stage::PlanReview.facts().files().collect();
        assert_eq!(plan_review, [FINAL_PLAN, "plan-review.json"]);
        assert!(Stage::Discover.facts().asks_first);
        assert_eq!(Stage::PlanReview.facts().items, ItemOf::Suggestion);
        let placed: Vec<_> = (Stage::ALL.into_iter())
            .filter(|s| s.facts().placed)
            .collect();
        assert_eq!(
            placed,
            [
                Stage::Discover,
                Stage::Plan,
                Stage::PlanReview,
                Stage::Build,
                Stage::Verify,
                Stage::AiReview,
                Stage::ManualTest,
            ]
        );
        assert_eq!(Stage::AiReview.key(), "ai-review");
        assert_eq!(Stage::ManualTest.key(), "manual-test");
    }

    #[test]
    fn a_stage_that_records_has_output_until_it_starts_over() {
        // Each stage with a record has output once it holds it, and none
        // after starting over: has_output and start_over read one row.
        for (at, stage) in Stage::ALL.into_iter().enumerate() {
            let Some(record) = stage.facts().record else {
                continue;
            };
            let mut f = crate::features::fixtures::feature("login", Vec::new(), at);
            assert_eq!(f.current(), Some(stage));
            assert!(!f.has_output(stage, |_| false), "{stage:?}");
            fill(&mut f, record);
            assert!(f.holds(record), "{stage:?}");
            assert!(f.has_output(stage, |_| false), "{stage:?}");
            assert!(f.start_over(stage, 9), "{stage:?}");
            assert!(!f.has_output(stage, |_| false), "{stage:?}");
        }
    }

    /// Make `f` hold `record`.
    fn fill(f: &mut Feature, record: Record) {
        match record {
            Record::PlanReview => {
                f.plan_review = Some(super::super::plan_review::PlanReview {
                    stamp: Some((1, 2)),
                    ..Default::default()
                })
            }
            Record::Verify => f.verify = Some(Default::default()),
            Record::Review => f.review = Some(Default::default()),
            Record::Viewed => {
                f.viewed.0.insert("api:src/a.rs".into(), "abc".into());
            }
            Record::Manual => f.manual = Some(Default::default()),
            Record::Shipping => f.shipping.prs.push(super::super::Pr {
                repo: "api".into(),
                url: "https://example.test/1".into(),
            }),
        }
    }
}
