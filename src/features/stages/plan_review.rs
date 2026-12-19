//! Plan review, gerdr's side: reading the reviewer's suggestions in, the
//! decisions on them, and the final plan (see `feature::plan_review`).
//!
//! The stage has two phases and one run at a time. While reviewing, its run
//! is the reviewer's; it is never `ready`, so the watch goes on looking at
//! its file and a rewrite is read in whenever it comes. What waits for the
//! user then is the review in the record. Once the decisions are made, the
//! reviewer's run is parked in the record and a fresh agent writes the final
//! plan: that goes as Plan's file does, up for review, approve or send back.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::{
    feature::{
        Feature, Stage, Status,
        patch::{self, Reading},
        plan_review::{self, Decision, Placed, PlanReview, Raw, State, Suggestion},
        review_items::{ItemOf, words},
    },
    features::{
        plural,
        stages::{
            code_check::Refusal,
            review_cards::{self, ItemAct},
        },
    },
    ui::toast::Level,
};

pub(crate) const STAGE: Stage = Stage::PlanReview;

/// A change the user makes to a feature's suggestions, on its page: the
/// flow makes it (`Engine::change_plan_review`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanChange {
    /// Decide suggestion `id`, `logged` saying so in the feature's log.
    Decide {
        id: String,
        decision: Decision,
        logged: String,
    },
    /// Accept every open suggestion but the questions still to answer:
    /// answers the ids accepted.
    AcceptAll,
    /// Open again those of `ids` still accepted: answers how many.
    ReopenAll {
        ids: Vec<String>,
    },
    /// Set suggestion `id`'s note; empty deletes it.
    Note {
        id: String,
        note: String,
    },
    /// Add a suggestion of the user's own: answers its id.
    Add {
        text: String,
    },
    EditChange {
        id: String,
        text: String,
    },
    EditOwn {
        id: String,
        text: String,
    },
    /// Delete one of the user's own: answers where it was, and it.
    DeleteOwn {
        id: String,
    },
    Restore {
        at: usize,
        suggestion: Box<Suggestion>,
    },
}

/// What was read off the thread once the stage's agent rested.
#[derive(Debug)]
pub struct PlanRead {
    pub reading: Reading,
    /// The suggestions, their citations checked, while reviewing.
    pub raws: Option<Result<Vec<Raw>, String>>,
    /// Where each suggestion goes in the plan once the run is read in, by
    /// id: the earlier ones too, an old record's never placed among them.
    /// Empty when the plan couldn't be read: then they stay where they were.
    pub placed: BTreeMap<String, Placed>,
}

/// The repositories a citation may name: those of the feature, and those
/// it keeps as context, by key and folder.
pub(crate) fn citable(feature: &Feature) -> Vec<(String, PathBuf)> {
    let repos = (feature.repos.iter()).map(|r| (r.key(), r.worktree.clone()));
    let context = (feature.context.iter()).map(|c| (c.key(), c.main.clone()));
    repos.chain(context).collect()
}

/// Where a citation of a suggestion is: its checkout, the file, and the
/// line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CitationPlace {
    pub root: PathBuf,
    pub file: PathBuf,
    pub line: usize,
}

/// The file of `citation` of a feature with `feature`'s repositories: its
/// checkout and the file itself, or why not, a citation being the agent's
/// word. It only looks at the file system.
pub(crate) fn citation_place(
    feature: &Feature,
    citation: &plan_review::Evidence,
) -> Result<(PathBuf, PathBuf), String> {
    let repos = citable(feature);
    let Some(root) = plan_review::locate(citation, &repos) else {
        return Err(match citation.repo.as_str() {
            "" => format!("Can't tell which repository {} is in", citation.file),
            repo => format!("This feature has no repository \u{201c}{repo}\u{201d}"),
        });
    };
    let path = root.join(&citation.file);
    let (Ok(top), Ok(real)) = (
        crate::sys::fs::canonical(root),
        crate::sys::fs::canonical(&path),
    ) else {
        return Err(format!("{} isn't there", citation.file));
    };
    if !real.starts_with(&top) {
        return Err(format!("{} is outside its repository", citation.file));
    }
    Ok((root.to_path_buf(), path))
}

/// Read what the code is and, while reviewing, the suggestions in `path`,
/// placed in the plan at `plan` as `review` comes to be once they are read
/// in as run `n`. Reads git and files: not for the UI thread.
pub(super) fn read_plan(
    feature: &Feature,
    path: &Path,
    plan: Option<&Path>,
    repos: &[(String, PathBuf)],
    n: u32,
) -> Result<PlanRead, String> {
    let reading = patch::read(feature)?;
    let review = feature.plan_review.as_ref();
    let writing = review.is_some_and(|r| r.writing);
    let mut placed = BTreeMap::new();
    let raws = (!writing).then(|| {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("reading {}: {e}", plan_review::FILE))?;
        let mut raws = plan_review::parse(&text).map_err(|lacks| lacks.join("; "))?;
        plan_review::check_citations(&mut raws, repos);
        match plan.map(|p| (p, std::fs::read_to_string(p))) {
            Some((_, Ok(plan_text))) => {
                placed = placements(review, n, &raws, &plan_text);
            }
            // Only less to go on: the cards and the plan doc say where.
            Some((p, Err(e))) => tracing::warn!("reading {}: {e}", p.display()),
            None => {}
        }
        Ok(raws)
    });
    Ok(PlanRead {
        reading,
        raws,
        placed,
    })
}

/// Where each suggestion of `review`, once `raws` are read in as run `n`,
/// goes in the plan reading `plan_text`, by id.
fn placements(
    review: Option<&PlanReview>,
    n: u32,
    raws: &[Raw],
    plan_text: &str,
) -> BTreeMap<String, Placed> {
    let mut review = review.cloned().unwrap_or_default();
    plan_review::import(&mut review, n, raws.to_vec());
    plan_review::place_all(&mut review, plan_text);
    (review.suggestions.into_iter())
        .filter_map(|s| Some((s.id, s.placed?)))
        .collect()
}

/// Give the suggestions of `review` their places of `placed`; one not
/// there (added since the read) keeps its own.
pub(crate) fn take_places(review: &mut PlanReview, placed: &BTreeMap<String, Placed>) {
    for s in &mut review.suggestions {
        if let Some(at) = placed.get(&s.id) {
            s.placed = Some(*at);
        }
    }
}

/// What `reading` shows the agent changed: uncommitted work anywhere, or
/// commits since the review started (`baseline`; none: it couldn't be read
/// then, and commits can't be told apart from older ones).
fn changed_code(reading: &Reading, baseline: Option<&str>) -> Vec<String> {
    let mut changed: Vec<String> = reading.code_dirty();
    changed.extend(reading.stray.iter().cloned());
    if baseline.is_some_and(|b| b != reading.patch) {
        let commits = reading.commits.iter().filter(|(_, n)| **n > 0);
        changed.extend(commits.map(|(repo, _)| repo.clone()));
    }
    changed.sort();
    changed.dedup();
    changed
}

/// Whether the Plan review agent left the code as it was when the review
/// began: it may only read.
pub(super) fn judge(feature: &Feature, read: &PlanRead) -> Result<(), Refusal> {
    let review = feature.plan_review.as_ref();
    let changed = changed_code(&read.reading, review.and_then(|r| r.baseline.as_deref()));
    if changed.is_empty() {
        return Ok(());
    }
    let repos = changed.join(", ");
    Err(Refusal::new(
        format!("the agent changed the code in {repos}"),
        format!(
            "The Plan review agent changed the code in {repos}; undo its changes for its work to be read, or start a fresh agent"
        ),
    ))
}

/// Whether `feature` has suggestions waiting to be decided, or decided and
/// waiting for the final plan.
pub(crate) fn deciding(feature: &Feature) -> Option<&PlanReview> {
    (feature.plan_review.as_ref()).filter(|r| r.stamp.is_some() && !r.writing)
}

/// `feature`'s suggestions, when they can be decided, commented on and
/// added to now (`review_cards::can_decide`): at Plan review, read, and no
/// final plan being written. Else why not, for a toast, as the page says it.
pub(crate) fn decidable(feature: &Feature) -> Result<&PlanReview, String> {
    let before = feature.current().is_none_or(|stage| stage < STAGE);
    if feature.status != Status::Open || before {
        let title = &feature.title;
        return Err(format!("\u{201c}{title}\u{201d} isn't at Plan review"));
    }
    match deciding(feature).filter(|_| review_cards::can_decide(feature, STAGE)) {
        Some(review) => Ok(review),
        None => {
            let why = review_cards::why_not_decide(feature, STAGE);
            Err(why.unwrap_or("The suggestions aren't read yet").to_owned())
        }
    }
}

/// Why something taken out of `feature`'s suggestions can't be put back:
/// they can't be decided any more.
fn why_not_restore(feature: &Feature) -> Option<String> {
    decidable(feature).err()
}

/// What a toast says of suggestion `id` once `decision` was made of it,
/// where it stood at `was`.
fn decided_text(id: &str, was: State, decision: &Decision) -> String {
    let w = words(ItemOf::Suggestion);
    let word = match (decision, was) {
        (Decision::Accept, _) => w.wanted,
        (Decision::Reject(_), _) => w.refused,
        (Decision::Clear, State::Accepted) => "no longer accepted",
        (Decision::Clear, _) => "reopened",
    };
    format!("Suggestion {id} {word}")
}

/// What a toast says of `n` questions accepting all left open: they wait
/// for an answer.
pub(crate) fn waiting_text(n: usize) -> String {
    match n {
        1 => "1 question waits for an answer".to_owned(),
        n => format!("{n} questions wait for an answer"),
    }
}

/// What a toast says once nothing of `review` is left to decide.
fn all_decided_text(review: &PlanReview) -> String {
    match review.count(State::Accepted) {
        0 => "All suggestions decided: none accepted".to_owned(),
        n => format!("All suggestions decided: {n} accepted"),
    }
}

impl crate::flow::view::View {
    /// The panes of this review's agents still there: the stage's run, and
    /// the reviewer parked while the final plan is written.
    pub(crate) fn plan_review_panes(&self, project: &str, slug: &str) -> Vec<String> {
        let Some(feature) = self.feature(project, slug) else {
            return Vec::new();
        };
        let parked = feature
            .plan_review
            .as_ref()
            .and_then(|r| r.reviewer.as_ref());
        (feature.runs.get(&STAGE).into_iter().chain(parked))
            .filter_map(|run| run.pane.clone())
            .filter(|pane| self.pane_there(project, pane))
            .collect()
    }

    /// Each suggestion of feature `slug` and how it stands: read before a
    /// web client's press, for `suggestions_said` after it.
    pub(crate) fn suggestion_states(&self, project: &str, slug: &str) -> Vec<(String, State)> {
        (self.feature(project, slug))
            .and_then(|f| f.plan_review.as_ref())
            .map_or_else(Vec::new, |r| {
                (r.suggestions.iter())
                    .map(|s| (s.id.clone(), s.state))
                    .collect()
            })
    }

    /// What the desktop's toast says once feature `slug`'s suggestions
    /// stood as `before` and stand as now, with its button: one decided
    /// (Undo, or what comes next once none is left), or all accepted.
    pub(crate) fn suggestions_said(
        &self,
        project: &str,
        slug: &str,
        before: &[(String, State)],
    ) -> Option<(String, Option<(String, crate::flow::button::Button)>)> {
        use crate::flow::{Act, button::Button};
        let review = self.feature(project, slug)?.plan_review.as_ref()?;
        let changed: Vec<(&str, State, State)> = (before.iter())
            .filter_map(|(id, was)| {
                let now = review.suggestion(id)?.state;
                (now != *was).then_some((id.as_str(), *was, now))
            })
            .collect();
        let button = |label: &str, act| Some((label.to_owned(), Button::act(project, slug, act)));
        match changed.as_slice() {
            [] => None,
            [(id, was, now)] => {
                let decides = *was == State::Open;
                if decides && review.open() == 0 {
                    let label = match review.any_accepted() {
                        true => "Write final plan",
                        false => "Use the plan as it is",
                    };
                    return Some((all_decided_text(review), button(label, Act::WriteFinalPlan)));
                }
                let decision = match now {
                    State::Accepted => Decision::Accept,
                    State::Rejected => Decision::Reject(String::new()),
                    State::Open => Decision::Clear,
                };
                let undo = decides.then(|| {
                    let change = PlanChange::Decide {
                        id: (*id).to_owned(),
                        decision: Decision::Clear,
                        logged: decided_text(id, *now, &Decision::Clear),
                    };
                    button("Undo", Act::PlanReview { change })
                });
                Some((decided_text(id, *was, &decision), undo.flatten()))
            }
            many if many.iter().all(|(_, _, now)| *now == State::Accepted) => {
                let ids: Vec<String> = many.iter().map(|(id, ..)| (*id).to_owned()).collect();
                let mut text = format!("{} accepted", plural(ids.len(), "suggestion"));
                if let waiting @ 1.. = review.waiting_answer() {
                    text = format!("{text}; {}", waiting_text(waiting));
                }
                let change = PlanChange::ReopenAll { ids };
                Some((text, button("Undo", Act::PlanReview { change })))
            }
            _ => None,
        }
    }

    /// The commands a client with no desk of its own sends for `act` on
    /// suggestion `id` of feature `slug`, `text` written for it (a reason,
    /// a comment, an answer), as the page's card does them; why not.
    pub(crate) fn suggestion_acts(
        &self,
        project: &str,
        slug: &str,
        id: &str,
        act: ItemAct,
        text: &str,
    ) -> Result<Vec<crate::flow::Act>, String> {
        let s = (self.feature(project, slug))
            .and_then(|f| f.plan_review.as_ref()?.suggestion(id))
            .ok_or_else(|| format!("There's no suggestion {id}"))?;
        let change = |change| crate::flow::Act::PlanReview { change };
        let note = |note: &str| {
            change(PlanChange::Note {
                id: id.to_owned(),
                note: note.to_owned(),
            })
        };
        let decide = |decision: Decision| {
            let done = decided_text(id, s.state, &decision);
            let logged = match &decision {
                Decision::Reject(why) => format!("{done}: {}", why.trim()),
                _ => done,
            };
            change(PlanChange::Decide {
                id: id.to_owned(),
                decision,
                logged,
            })
        };
        // A question is accepted by answering it.
        let question = s.kind == plan_review::Kind::Question && s.state == State::Open;
        Ok(match act {
            ItemAct::Decide(decision) => match Decision::from_item(decision) {
                Decision::Accept if s.unanswered() && text.is_empty() => {
                    return Err(format!("Answer {id} first: it is a question"));
                }
                Decision::Accept if s.unanswered() => vec![note(text), decide(Decision::Accept)],
                decision => vec![decide(decision)],
            },
            ItemAct::AskRefuse => vec![decide(Decision::Reject(text.to_owned()))],
            ItemAct::Comment if question && !text.is_empty() => {
                vec![note(text), decide(Decision::Accept)]
            }
            ItemAct::Comment => vec![note(text)],
            ItemAct::Answer => vec![note(text), decide(Decision::Accept)],
            ItemAct::DeleteComment
                if s.kind == plan_review::Kind::Question && s.state == State::Accepted =>
            {
                return Err(
                    "An accepted question keeps its answer: take the decision back first".into(),
                );
            }
            ItemAct::DeleteComment => vec![note("")],
            ItemAct::DeleteOwn => vec![change(PlanChange::DeleteOwn { id: id.to_owned() })],
            ItemAct::Edit | ItemAct::Show | ItemAct::OpenCode => {
                return Err("Not from the web view".into());
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn reading(patch: &str) -> Reading {
        Reading {
            patch: patch.into(),
            commits: BTreeMap::from([("api".to_owned(), 2), ("web".to_owned(), 0)]),
            ..Reading::default()
        }
    }

    #[test]
    fn the_code_counts_as_changed_only_past_where_the_review_began() {
        // A Build started over keeps its commits: those aren't the agent's.
        assert!(changed_code(&reading("p1"), Some("p1")).is_empty());
        assert_eq!(changed_code(&reading("p2"), Some("p1")), ["api"]);
        // Not known where it began: commits can't be told apart.
        assert!(changed_code(&reading("p2"), None).is_empty());
        let mut dirty = reading("p1");
        dirty.dirty = vec!["web".into()];
        dirty.stray = vec!["docs".into(), "web".into()];
        assert_eq!(changed_code(&dirty, Some("p1")), ["docs", "web"]);
        assert_eq!(changed_code(&dirty, None), ["docs", "web"]);
    }

    #[test]
    fn suggestions_wait_only_once_read_and_until_the_final_plan_starts() {
        let mut f = crate::features::fixtures::feature(
            "a",
            vec![crate::features::fixtures::repo("api", true)],
            2,
        );
        assert!(deciding(&f).is_none());
        f.plan_review = Some(PlanReview::default());
        assert!(deciding(&f).is_none(), "the agent hasn't written yet");
        f.plan_review.as_mut().unwrap().stamp = Some((1, 1));
        assert!(deciding(&f).is_some());
        f.plan_review.as_mut().unwrap().writing = true;
        assert!(deciding(&f).is_none());
    }

    fn at_plan_review() -> Feature {
        crate::features::fixtures::feature(
            "a",
            vec![crate::features::fixtures::repo("api", true)],
            2,
        )
    }

    #[test]
    fn suggestions_are_decided_only_at_plan_review_once_read_and_not_while_writing() {
        let mut f = at_plan_review();
        assert_eq!(f.current(), Some(STAGE));
        assert!(decidable(&f).unwrap_err().contains("decide once it's read"));
        f.plan_review = Some(PlanReview {
            stamp: Some((1, 1)),
            ..PlanReview::default()
        });
        assert!(decidable(&f).is_ok());
        f.plan_review.as_mut().unwrap().writing = true;
        assert_eq!(
            decidable(&f).unwrap_err(),
            review_cards::SUGGESTIONS_WRITING
        );
        f.plan_review.as_mut().unwrap().writing = false;
        f.tick(2, "you", None);
        assert_eq!(decidable(&f).unwrap_err(), review_cards::SUGGESTIONS_DONE);
        assert_eq!(why_not_restore(&f).unwrap(), review_cards::SUGGESTIONS_DONE);
        let api = crate::features::fixtures::repo("api", true);
        let early = crate::features::fixtures::feature("b", vec![api], 1);
        assert_eq!(early.current(), Some(Stage::Plan));
        assert!(
            decidable(&early)
                .unwrap_err()
                .contains("isn't at Plan review")
        );
    }

    #[test]
    fn a_decision_is_said_in_a_suggestions_words() {
        let reject = Decision::Reject("no".into());
        assert_eq!(
            decided_text("r1-2", State::Open, &Decision::Accept),
            "Suggestion r1-2 accepted"
        );
        assert_eq!(
            decided_text("r1-2", State::Open, &reject),
            "Suggestion r1-2 rejected"
        );
        assert_eq!(
            decided_text("r1-2", State::Accepted, &Decision::Clear),
            "Suggestion r1-2 no longer accepted"
        );
        assert_eq!(
            decided_text("r1-2", State::Rejected, &Decision::Clear),
            "Suggestion r1-2 reopened"
        );
        let mut review = PlanReview::default();
        plan_review::add_own(&mut review, "Mine").unwrap();
        assert_eq!(
            all_decided_text(&review),
            "All suggestions decided: 1 accepted"
        );
        review.suggestions[0].state = State::Rejected;
        assert_eq!(
            all_decided_text(&review),
            "All suggestions decided: none accepted"
        );
        for text in [
            decided_text("r1-2", State::Accepted, &Decision::Clear),
            all_decided_text(&review),
        ] {
            assert!(!text.ends_with('.'), "{text}");
            assert!(!text.to_lowercase().contains("fix"), "{text}");
        }
    }

    #[test]
    fn questions_left_open_wait_for_an_answer() {
        assert_eq!(waiting_text(1), "1 question waits for an answer");
        assert_eq!(waiting_text(2), "2 questions wait for an answer");
    }

    #[test]
    fn a_run_read_in_places_every_suggestion_an_old_one_too() {
        let plan = "# Plan\n## Storage\nKeep rows in SQLite.\n## Sync\nPush on save.\n";
        let mut review = PlanReview {
            n: 1,
            ..PlanReview::default()
        };
        // An old record's: never placed.
        review.suggestions.push(Suggestion {
            id: "r1-1".into(),
            plan: "Sync".into(),
            run: 1,
            ..Suggestion::default()
        });
        let text = r#"{"suggestions": [{"kind": "question", "plan": "Storage", "title": "t",
            "why": "w", "change": "c", "plan_quote": "keep rows in **SQLite**"}]}"#;
        let raws = plan_review::parse(text).unwrap();
        let placed = placements(Some(&review), 2, &raws, plan);
        assert_eq!(placed.get("r1-1"), Some(&Placed::Heading(4)));
        assert_eq!(placed.get("r2-1"), Some(&Placed::Quote(3)));
        // The record takes them as it is when read in; one added since keeps
        // its own.
        plan_review::add_own(&mut review, "Mine").unwrap();
        plan_review::import(&mut review, 2, raws);
        take_places(&mut review, &placed);
        let at = |id: &str| review.suggestion(id).unwrap().placed;
        assert_eq!(at("r1-1"), Some(Placed::Heading(4)));
        assert_eq!(at("r2-1"), Some(Placed::Quote(3)));
        assert_eq!(at("u1"), None);
    }

    #[test]
    fn a_citation_opens_only_inside_its_repository() {
        let dir = std::env::temp_dir().join(format!("gerdr-plan-citation-{}", std::process::id()));
        let repo = dir.join("api");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(dir.join("secret"), "x").unwrap();
        let mut f = crate::features::fixtures::feature(
            "a",
            vec![crate::features::fixtures::repo("api", true)],
            2,
        );
        f.repos[0].worktree = repo.clone();
        let cite = |file: &str, repo: &str| plan_review::Evidence {
            repo: repo.into(),
            file: file.into(),
            line: 1,
            quote: "q".into(),
            found: None,
        };
        let (root, path) = citation_place(&f, &cite("src/a.rs", "")).unwrap();
        assert_eq!((root, path), (repo.clone(), repo.join("src/a.rs")));
        assert!(
            citation_place(&f, &cite("src/none.rs", ""))
                .unwrap_err()
                .contains("isn't there")
        );
        assert!(
            citation_place(&f, &cite("../secret", ""))
                .unwrap_err()
                .contains("outside")
        );
        assert!(
            citation_place(&f, &cite("src/a.rs", "other"))
                .unwrap_err()
                .contains("other")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_citation_is_checked_before_it_is_read_in() {
        let dir = std::env::temp_dir().join(format!("gerdr-plan-read-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.rs"), "fn real() {}\n").unwrap();
        let text = r#"{"suggestions": [{"kind": "gap", "plan": "p", "title": "t", "why": "w",
            "change": "c", "evidence": [
              {"file": "a.rs", "line": 1, "quote": "fn real()"},
              {"file": "a.rs", "line": 1, "quote": "fn made_up()"}]}]}"#;
        let mut raws = plan_review::parse(text).unwrap();
        plan_review::check_citations(&mut raws, &[("api".to_owned(), dir.clone())]);
        let mut review = PlanReview::default();
        plan_review::import(&mut review, 1, raws);
        let found: Vec<_> = review.suggestions[0]
            .evidence
            .iter()
            .map(|e| e.found)
            .collect();
        assert_eq!(found, [Some(true), Some(false)]);
        assert_eq!(review.not_found(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
