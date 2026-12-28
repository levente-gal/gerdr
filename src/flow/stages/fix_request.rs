//! A fix request: what a stage asks to have fixed, and what the round takes
//! from it. Every stage starts its fix rounds with one call, `start_fixes`,
//! and the order of its steps is known here only (ADR 0041).

use crate::{
    feature::{
        self, Feature, Stage, Status,
        fix_round::{self, CommentFix, FixRound, GiveBack, VerifyFix},
        manual,
        review_import::{self, FindingState},
        store,
    },
    features::stages::{code_review::COMMENTS, fix::FixStart},
    flow::engine::Effect,
    git::repos::review::{self, Review},
};
use std::path::{Path, PathBuf};

/// What a stage asks to have fixed.
pub(in crate::flow) struct FixRequest {
    /// The stage asking.
    pub asked: Stage,
    /// Its name, for the log, the toasts and the prompts: "2 findings".
    pub what: String,
    /// What to fix, as Markdown for the agent.
    pub text: String,
    /// The plan gerdr wrote of it, made at once; none: the agent writes one
    /// for the user to review.
    pub plan: Option<String>,
    pub takes: Takes,
    /// How the user started it, to start it so again once they picked which
    /// agent takes it; none: they aren't asked.
    pub again: Option<FixStart>,
    /// The agent they picked then: a fresh one, or the one there. The page's
    /// fix switch goes with it once the round starts.
    pub picked: Option<bool>,
}

/// What a round takes from the stage asking, once it starts. What dropping
/// it gives back is `GiveBack`.
pub(in crate::flow) enum Takes {
    /// Verify's `failures`: they stay on its run, and go on record with the
    /// round.
    Failures(Vec<String>),
    /// AI review's findings to fix, marked sent, and the user's comments in
    /// its diff if there are any (`comments`).
    Findings { comments: bool },
    /// Code review's comments.
    Comments,
    /// Manual test's failures and issues not sent yet, marked sent.
    Manual,
    /// Nothing. A shipped feature opens again at Ship, its log saying why.
    Ship(&'static str),
}

impl Takes {
    fn comments(&self) -> bool {
        matches!(self, Takes::Comments | Takes::Findings { comments: true })
    }
}

/// Open `f`'s next round, asked by stage `asked` for `what`, in file `input`.
/// `plan`: the one gerdr wrote for it, waiting at once.
fn open_round(f: &mut Feature, asked: Stage, what: &str, input: PathBuf, plan: Option<&str>) {
    let (n, now) = (f.fix_rounds + 1, feature::now());
    f.fix_rounds = n;
    f.fix_asked.insert(n, asked);
    f.last_fix_round = None;
    // Asked from Manual test, its fixes leave the feature there: the user
    // goes on trying it as they land.
    if f.current() == Some(Stage::ManualTest) {
        f.carry = Some(n);
    }
    let mut round = FixRound::new(n, what, input, f.current().unwrap_or(Stage::Build), now);
    round.trail.run = match asked {
        Stage::AiReview => f.review.as_ref().map(|r| r.n),
        Stage::Verify => f.verify.as_ref().map(|r| r.n),
        _ => None,
    };
    if let Some(plan) = plan {
        round.trail.unplanned = true;
        round.plan_ready(fix_round::items(plan, &[]), now);
    }
    f.fix_round = Some(round);
    f.log(now, format!("Fix round {n} started: {what}"));
}

/// Take from `f` what its round just opened was asked to fix, and note on
/// the round what that was and what it gives back. `copy`: the user's
/// comments, as kept.
fn take(f: &mut Feature, takes: Takes, copy: Option<PathBuf>, criteria: &[manual::Criterion]) {
    let n = f.fix_rounds;
    let (asked, back) = match takes {
        Takes::Failures(failures) => {
            let run = f.verify.clone().unwrap_or_default();
            // Its agent is known once it is told.
            let mut fix = VerifyFix::new(n, &run, String::new());
            // Asked while the checks run: what failed so far.
            if fix.failures.is_empty() {
                fix.failures = failures;
            }
            f.verify_fixes.push(fix);
            (Vec::new(), GiveBack::Nothing)
        }
        Takes::Findings { .. } => {
            let mut ids = Vec::new();
            for finding in f.review.iter_mut().flat_map(|r| &mut r.findings) {
                if finding.state == FindingState::Fix {
                    finding.state = FindingState::Sent;
                    finding.made = false;
                    finding.kept = false;
                    ids.push(finding.id.clone());
                }
            }
            let asked = review_import::asked(f.review.as_ref(), &ids);
            (
                asked,
                GiveBack::Findings {
                    ids,
                    comments: copy,
                },
            )
        }
        Takes::Comments => {
            f.comment_fixes.push(CommentFix {
                round: n,
                made: Vec::new(),
            });
            let back = copy.map_or(GiveBack::Nothing, |copy| GiveBack::Comments {
                ids: (0..review::load_file(&copy).comments.len())
                    .map(review::comment_id)
                    .collect(),
                copy,
            });
            (Vec::new(), back)
        }
        Takes::Manual => {
            let asked = manual::asked(f.manual.as_ref(), criteria);
            let checks = manual::mark_sent(&mut f.manual, criteria);
            (asked, GiveBack::Manual { checks })
        }
        Takes::Ship(_) => (Vec::new(), GiveBack::Nothing),
    };
    if let Some(round) = f.fix_round.as_mut() {
        round.trail.asked = asked;
        round.give_back = back;
    }
}

impl crate::flow::engine::Engine {
    /// Start a fix round on feature `slug` for `request`. Whether it
    /// started. Refused, it says why, and nothing changed; nor did it while
    /// the user is asked which agent takes it, whose answer starts it again.
    ///
    /// What can fail comes first. Then the round opens with what it took and
    /// gives back, in one change of the record, and only then is its agent
    /// told.
    pub(in crate::flow) fn start_fixes(
        &mut self,
        project: &str,
        slug: &str,
        request: FixRequest,
    ) -> bool {
        // Worked on apart: the record changes once nothing can refuse.
        let Some(mut f) = self.feature(project, slug).cloned() else {
            return false;
        };
        let FixRequest {
            asked,
            what,
            text,
            plan,
            takes,
            again,
            picked,
        } = request;
        if let Takes::Ship(log) = &takes
            && f.status == Status::Done
        {
            let now = feature::now();
            f.untick(Stage::Ship, now);
            f.log(now, *log);
        }
        if let Some(why) = self.fixes_refusal(&f, &what) {
            self.show_warning(why);
            return false;
        }
        match (picked, again) {
            (Some(fresh), _) => f.fresh_fixes = fresh,
            (None, Some(again)) if self.ask_fix_agent(&f, again) => return false,
            _ => {}
        }
        let data = store::dir(None, project, slug);
        let copy = match takes.comments() {
            true => match keep_comments(&data, f.fix_rounds + 1) {
                Ok(copy) => Some(copy),
                Err(err) => {
                    tracing::warn!("keeping the comments of {project}/{slug}: {err}");
                    self.show_error(format!(
                        "Fixes not started: couldn't keep a copy of the comments ({err})"
                    ));
                    return false;
                }
            },
            false => None,
        };
        let Some(input) = self.write_fix_input(&f, &what, &text) else {
            return false;
        };
        if !self.keep_last_plan(&f) {
            return false;
        }
        if let Some(plan) = &plan {
            let path = fix_round::path(&data);
            if let Err(err) = crate::projects::write_atomic(&path, plan.as_bytes()) {
                tracing::warn!("writing {}: {err}", path.display());
                self.show_error(format!("Couldn't write {}: {err}", fix_round::FILE));
                return false;
            }
        }
        open_round(&mut f, asked, &what, input, plan.as_deref());
        let criteria = match takes {
            Takes::Manual => {
                self.view.load_criteria(project, slug);
                self.view.features.criteria(project, slug).to_vec()
            }
            _ => Vec::new(),
        };
        let comments = takes.comments();
        let looked = matches!(takes, Takes::Comments | Takes::Findings { .. });
        take(&mut f, takes, copy, &criteria);
        let n = f.fix_rounds;
        let Some(held) = self.feature_mut(project, slug) else {
            return false;
        };
        *held = f;
        self.save_feature(project, slug);
        self.forget_fix_watch(project, slug);
        if comments {
            self.sent_comments_go(project, slug, &data);
        }
        if looked {
            self.out.push(Effect::FixesStarted {
                project: project.to_owned(),
                slug: slug.to_owned(),
                stage: asked,
            });
        }
        tracing::info!("feature {project}/{slug}: {what} sent to Build, fix round {n}");
        // Not sent: its plan waits on the page, with what was said of why.
        let told = match plan {
            Some(_) => self.make_unplanned_fixes(project, slug),
            None => {
                self.ask_fix_plan(project, slug);
                true
            }
        };
        if let Some(f) = self.feature_mut(project, slug)
            && let Some(fix) = f.verify_fixes.iter_mut().find(|fix| fix.round == n)
        {
            fix.agent = (f.runs.get(&Stage::Build)).map_or_else(String::new, |r| r.agent.clone());
            self.save_feature(project, slug);
        }
        if told {
            self.show_build_agent(project, slug);
        }
        true
    }

    /// Why no fix round of `what` can start on `f` now. None: one can.
    pub(super) fn fixes_refusal(&self, f: &Feature, what: &str) -> Option<String> {
        if f.status != Status::Open || !f.is_done(Stage::Build) {
            return Some(format!(
                "\u{201c}{}\u{201d} isn't built yet; nothing to send {what} to",
                f.title
            ));
        }
        self.fix_round_refusal(f)
    }

    /// Delete the comments sent of feature `slug`, kept for its round
    /// already: they don't wait to be sent once more.
    fn sent_comments_go(&mut self, project: &str, slug: &str, data: &Path) {
        let path = data.join(COMMENTS);
        if let Err(err) = review::save_file(&path, &Review::default()) {
            tracing::warn!("deleting {}: {err}", path.display());
            self.show_error(format!("Couldn't delete the sent comments: {err}"));
        }
        self.code_comments_changed(project, slug);
        self.probe_feature(project, slug);
    }
}

/// Keep a copy of the comments in feature folder `data` for round `n` to
/// give back: where.
fn keep_comments(data: &Path, n: u32) -> std::io::Result<PathBuf> {
    let copy = fix_round::comments_copy(data, n);
    if let Some(dir) = copy.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::copy(data.join(COMMENTS), &copy)?;
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::{
        feature::{
            Pr, ShipProblem, Stage, Status,
            agents::StageRun,
            fix_round::{self, FixPhase, GiveBack},
            manual::{self, Verdict},
            pr::CiCheck,
            review_import::{AiReview, Finding, FindingState},
            ship::PrState,
            store,
            verify::VerifyRun,
            watch::{Look, Presence},
        },
        features::{
            fixtures,
            stages::{
                agents::{Pick, stage_pick},
                code_review::COMMENTS,
                fix::{FixStart, Go, build_log},
            },
        },
        flow::{
            Act, Version,
            engine::{Effect, Engine, Fake, Seen},
            watching::FixesSeen,
        },
        git::repos::review::{self, Comment, Review},
        github::{ci::CiState, state},
        panes::herdr::AgentStatus,
    };

    const P: &str = "acme";
    const S: &str = "a";

    /// A feature its stage can start a round from, its files in a folder of
    /// its own, its Build agent open in pane `p1`.
    struct Flow {
        engine: Engine,
        root: PathBuf,
    }

    impl Drop for Flow {
        fn drop(&mut self) {
            store::TEST_ROOT.with_borrow_mut(|r| *r = None);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn at(stage: Stage) -> Flow {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("gerdr-fix-start-{}-{n}", std::process::id()));
        store::TEST_ROOT.with_borrow_mut(|r| *r = Some(root.clone()));
        let data = store::dir(None, P, S);
        std::fs::create_dir_all(data.join("prompts")).unwrap();
        let done = Stage::ALL.iter().position(|s| *s == stage).unwrap();
        let mut f = fixtures::feature(S, vec![fixtures::repo("api", true)], done);
        let build = StageRun {
            n: 4,
            agent: "claude".into(),
            pane: Some("p1".into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Build, build);
        f.verify = Some(VerifyRun {
            n: 2,
            finished: Some(9),
            passed: Some(false),
            failures: vec!["api: `cargo test`: exit 1".into()],
            ..Default::default()
        });
        let finding = |id: &str, state| Finding {
            id: id.into(),
            title: format!("Finding {id}"),
            state,
            ..Default::default()
        };
        f.review = Some(AiReview {
            n: 1,
            findings: vec![
                finding("r1-1", FindingState::Fix),
                finding("r1-2", FindingState::Dismissed),
            ],
            ..Default::default()
        });
        manual::add_comment(&mut f.manual, "The price is wrong", "p", 5);
        f.shipping.problem = Some(ShipProblem {
            at: 3,
            why: "pre-commit hook failed".into(),
            on_github: false,
        });
        f.shipping.prs.push(Pr {
            repo: "api".into(),
            url: "https://github.com/o/api/pull/3".into(),
        });
        let fake = Fake::default();
        let mut seen = Seen::default();
        seen.panes.insert("p1".into());
        fake.sessions.lock().unwrap().insert("gerdr-a".into(), seen);
        let mut engine = Engine::new(Box::new(fake));
        let project = serde_json::json!({
            "id": P, "name": "Acme", "session": "gerdr-a", "created": 0, "last_used": 0, "workspaces": [],
        });
        engine.projects.projects = vec![serde_json::from_value(project).unwrap()];
        // The agent picked is the one there: the round goes to it.
        if let Pick::Agent(_, base) = stage_pick(&f, Stage::Build, None, &engine.view.cli_agents) {
            f.runs.get_mut(&Stage::Build).unwrap().base = base;
        }
        engine.view.features.all.insert(P.into(), vec![f]);
        engine.facts.shown = Some(P.into());
        (engine.view.mirror.panes.entry(P.into()).or_default().here).insert("p1".into());
        let pr = PrState {
            state: "OPEN".into(),
            checks: vec![CiCheck {
                name: "test".into(),
                state: CiState::Failed,
                link: None,
            }],
            ..Default::default()
        };
        let github = state::GithubState {
            features: [(
                S.to_owned(),
                state::FeatureGithub {
                    prs: [("api".to_owned(), Ok(pr))].into(),
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        };
        engine
            .view
            .take_github(P, Version { boot: 1, n: 1 }, github);
        Flow { engine, root }
    }

    impl Flow {
        fn f(&self) -> &crate::feature::Feature {
            self.engine.feature(P, S).unwrap()
        }

        fn act(&mut self, act: Act) -> serde_json::Value {
            self.engine.out.clear();
            self.engine.act(P, S, act)
        }

        fn comments(&self) -> usize {
            review::load_file(&store::dir(None, P, S).join(COMMENTS))
                .comments
                .len()
        }

        fn comment(&self) {
            let comment = Comment {
                root: "/work/.features/bulk/api".into(),
                path: "src/a.rs".into(),
                text: "Rename it".into(),
                ..Default::default()
            };
            let review = Review {
                comments: vec![comment],
                ..Default::default()
            };
            review::save_file(&store::dir(None, P, S).join(COMMENTS), &review).unwrap();
        }

        fn said(&self) -> Vec<&str> {
            (self.engine.out.iter())
                .filter_map(|e| match e {
                    Effect::Say { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect()
        }

        /// How many lines were typed into the Build agent.
        fn told(&self) -> usize {
            (self.engine.out.iter())
                .filter(|e| matches!(e, Effect::Drive { pane, .. } if pane == "p1"))
                .count()
        }

        /// Its Build agent's context is full: a start asks which agent.
        #[cfg(feature = "desktop")]
        fn agent_full(&mut self) {
            let mut probe = crate::features::tests::probe(None);
            let full = crate::ai_work::context::Context {
                used: 190_000,
                window: Some(200_000),
            };
            probe.contexts.insert(Stage::Build, (4, full));
            (self.engine.view.features).took_probe(&(P.to_owned(), S.to_owned()), probe);
        }

        #[cfg(feature = "desktop")]
        fn asks(&self) -> bool {
            (self.engine.out.iter()).any(|e| matches!(e, Effect::Ask(_)))
        }

        /// What dropping a round must put back.
        fn source(&self) -> String {
            let f = self.f();
            let findings: Vec<_> = (f.review.iter().flat_map(|r| &r.findings))
                .map(|f| (&f.id, f.state))
                .collect();
            let sent: Vec<_> = (f.manual.iter().flat_map(|m| &m.checks))
                .map(|c| (&c.id, c.state, c.sent))
                .collect();
            format!("{findings:?} {sent:?} {}", self.comments())
        }
    }

    /// Each kind, its stage, and whether it goes with no plan asked for.
    fn kinds() -> Vec<(Stage, FixStart, bool)> {
        [false, true]
            .into_iter()
            .flat_map(|unplanned| {
                let planning = !unplanned;
                [
                    (Stage::Verify, FixStart::Verify { unplanned }),
                    (Stage::AiReview, FixStart::Findings { unplanned }),
                    (Stage::CodeReview, FixStart::CodeReview { unplanned }),
                    (Stage::ManualTest, FixStart::ManualTest { unplanned }),
                    (Stage::Ship, FixStart::ShipCi { planning }),
                    (Stage::Ship, FixStart::ShipProblem { planning }),
                ]
                .map(|(stage, start)| (stage, start, unplanned))
            })
            .collect()
    }

    #[test]
    fn every_stage_starts_a_round_and_dropping_it_gives_back_what_it_took() {
        for (stage, start, unplanned) in kinds() {
            let mut t = at(stage);
            if matches!(stage, Stage::AiReview | Stage::CodeReview) {
                t.comment();
            }
            let before = t.source();
            t.act(start.act(None));
            let said = t.said().join("; ");
            let f = t.f();
            let round = f
                .fix_round
                .clone()
                .unwrap_or_else(|| panic!("{start:?}: {said}"));
            let phase = match unplanned {
                true => FixPhase::Fixing,
                false => FixPhase::Planning,
            };
            assert_eq!(
                (round.n, round.stage, round.phase()),
                (1, stage, phase),
                "{start:?}: {said}"
            );
            assert_eq!(round.trail.unplanned, unplanned, "{start:?}");
            assert_eq!(f.fix_asked.get(&1), Some(&stage), "{start:?}");
            assert_eq!(t.told(), 1, "{start:?}: {said}");
            let input = std::fs::read_to_string(&round.input).unwrap();
            assert!(input.contains("# Acceptance criteria"), "{input}");
            let asked: Vec<&str> = round.trail.asked.iter().map(|a| a.id.as_str()).collect();
            // What it took, and what it says it gives back.
            match (stage, &round.give_back) {
                (Stage::Verify, GiveBack::Nothing) => {
                    let fix = f.verify_fixes.last().unwrap();
                    assert_eq!((fix.round, fix.run, fix.agent.as_str()), (1, 2, "claude"));
                    assert_eq!(fix.failures.len(), 1);
                }
                (Stage::AiReview, GiveBack::Findings { ids, comments }) => {
                    assert_eq!(ids, &["r1-1"]);
                    assert_eq!(asked, ["r1-1"]);
                    assert_eq!(
                        comments.as_ref(),
                        Some(&fix_round::comments_copy(&store::dir(None, P, S), 1))
                    );
                    let states: Vec<_> = f
                        .review
                        .iter()
                        .flat_map(|r| &r.findings)
                        .map(|f| f.state)
                        .collect();
                    assert_eq!(states, [FindingState::Sent, FindingState::Dismissed]);
                    assert_eq!(t.comments(), 0);
                }
                (Stage::CodeReview, GiveBack::Comments { ids, .. }) => {
                    assert_eq!(ids, &["C1"]);
                    assert_eq!(f.comment_fixes.len(), 1);
                    assert_eq!(t.comments(), 0);
                }
                (Stage::ManualTest, GiveBack::Manual { checks }) => {
                    assert_eq!(checks.len(), 1);
                    assert_eq!(asked.len(), 1);
                    let sent = f.manual.iter().flat_map(|m| &m.checks);
                    assert!(sent.into_iter().all(|c| c.sent && c.state == Verdict::Fail));
                }
                (Stage::Ship, GiveBack::Nothing) => {}
                (_, back) => panic!("{start:?} gives back {back:?}"),
            }
            t.act(Act::DropFixPlan);
            assert!(t.f().fix_round.is_none(), "{start:?}");
            assert_eq!(t.source(), before, "{start:?}");
            assert_eq!(t.f().status, Status::Open);
        }
    }

    #[test]
    fn a_refused_start_changes_nothing() {
        for (stage, start, _) in kinds() {
            let mut t = at(stage);
            t.comment();
            // Its plan open, no other round starts.
            let f = t.engine.feature_mut(P, S).unwrap();
            *f = fixtures::in_round(f.clone(), stage, FixPhase::Ready);
            let (before, source) = (t.f().clone(), t.source());
            t.act(start.act(None));
            assert!(
                t.said().iter().any(|s| s.contains("has a fix plan open")),
                "{start:?}: {:?}",
                t.said()
            );
            assert_eq!(*t.f(), before, "{start:?}");
            assert_eq!(t.source(), source, "{start:?}");
            assert_eq!(t.told(), 0, "{start:?}");
        }
    }

    #[test]
    fn a_shipped_feature_opens_at_ship_for_its_fixes() {
        for start in [
            FixStart::ShipCi { planning: true },
            FixStart::ShipProblem { planning: false },
        ] {
            let mut t = at(Stage::Ship);
            t.engine.feature_mut(P, S).unwrap().tick(8, "you", None);
            assert_eq!(t.f().status, Status::Done);
            t.act(start.act(None));
            assert_eq!(t.f().status, Status::Open, "{start:?}");
            assert_eq!(t.f().current(), Some(Stage::Ship));
            let logged =
                |e: &&crate::feature::Event| e.what.ends_with("Ship to do again once fixed");
            assert_eq!(t.f().history.iter().filter(logged).count(), 1);
            assert_eq!(t.f().fix_round.as_ref().map(|r| r.stage), Some(Stage::Ship));
            // Dropped, it stays open there.
            t.act(Act::DropFixPlan);
            assert_eq!(t.f().current(), Some(Stage::Ship));
        }
    }

    #[test]
    fn comments_that_cant_be_kept_stay_and_no_round_starts() {
        for (stage, start, _) in kinds() {
            if !matches!(stage, Stage::AiReview | Stage::CodeReview) {
                continue;
            }
            let mut t = at(stage);
            t.comment();
            // Nothing can be copied over a folder.
            let copy = fix_round::comments_copy(&store::dir(None, P, S), 1);
            std::fs::create_dir_all(copy).unwrap();
            let (before, source) = (t.f().clone(), t.source());
            t.act(start.act(None));
            assert!(
                t.said()[0].starts_with("Fixes not started: couldn't keep a copy"),
                "{:?}",
                t.said()
            );
            assert_eq!(*t.f(), before, "{start:?}");
            assert_eq!(t.source(), source, "{start:?}");
            assert_eq!(t.told(), 0);
        }
    }

    #[test]
    fn a_round_has_what_it_took_before_its_agent_is_told() {
        let mut t = at(Stage::CodeReview);
        t.comment();
        t.act(FixStart::CodeReview { unplanned: false }.act(None));
        let at = |is: fn(&Effect) -> bool| t.engine.out.iter().position(is).unwrap();
        let told = at(|e| matches!(e, Effect::Drive { .. }));
        assert!(at(|e| matches!(e, Effect::CodeComments { .. })) < told);
        // Every desktop looking at them is done with them.
        assert!(at(|e| matches!(e, Effect::FixesStarted { .. })) < told);
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn asked_which_agent_takes_it_nothing_changed_yet() {
        for (stage, start, _) in kinds() {
            let mut t = at(stage);
            t.comment();
            if stage == Stage::Ship {
                t.engine.feature_mut(P, S).unwrap().tick(8, "you", None);
                assert_eq!(t.f().status, Status::Done);
            }
            t.agent_full();
            let (before, source) = (t.f().clone(), t.source());
            t.act(start.act(None));
            assert!(t.asks(), "{start:?}");
            // Esc says nothing to the flow: a shipped feature stays closed.
            assert_eq!(*t.f(), before, "{start:?}");
            assert_eq!(t.source(), source, "{start:?}");
        }
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn the_agent_picked_takes_that_round_only() {
        for (stage, start, _) in kinds() {
            for fresh in [false, true] {
                let mut t = at(stage);
                t.comment();
                t.agent_full();
                t.engine.feature_mut(P, S).unwrap().fresh_fixes = !fresh;
                let open = t.f().clone();
                // Refused, the pick is gone with its start.
                *t.engine.feature_mut(P, S).unwrap() =
                    fixtures::in_round(open.clone(), stage, FixPhase::Ready);
                t.act(start.act(Some(fresh)));
                assert_eq!(t.f().fresh_fixes, !fresh, "{start:?}");
                *t.engine.feature_mut(P, S).unwrap() = open;
                t.act(start.act(None));
                assert_eq!(t.asks(), fresh, "{start:?}: {:?}", t.said());
            }
            let mut t = at(stage);
            t.comment();
            t.agent_full();
            t.act(start.act(Some(false)));
            assert!(!t.asks(), "{start:?}");
            assert!(t.f().fix_round.is_some(), "{start:?}: {:?}", t.said());
            assert!(!t.f().fresh_fixes, "{start:?}");
        }
    }

    /// A round of two fix groups at Verify, its first made by the agent in
    /// `p1`, which is full and rests: who makes the second is asked.
    #[cfg(feature = "desktop")]
    fn asked_of_the_next_group() -> Flow {
        let mut t = at(Stage::Verify);
        t.act(FixStart::Verify { unplanned: true }.act(Some(false)));
        let round = (t.engine.feature_mut(P, S).unwrap().fix_round.as_mut()).unwrap();
        round.items = vec!["F1 a".into(), "F2 b".into()];
        round.groups = [0, 1]
            .map(|i| fix_round::FixGroup {
                name: String::new(),
                items: vec![i],
            })
            .into();
        t.agent_full();
        t.engine.fixes_seen(P, S, rests(Presence::Here));
        t
    }

    /// Its agent at rest or gone, the second group's fix left.
    fn rests(presence: Presence) -> FixesSeen {
        let long = std::time::Duration::from_secs(3_600);
        FixesSeen {
            look: Look {
                status: (presence == Presence::Here).then_some(AgentStatus::Idle),
                presence,
                worked: true,
                since: long,
                still: long,
                rested: Some(long),
                told: 0,
            },
            left: vec!["F2 b".into()],
            kept: Vec::new(),
            blocked: None,
            probe: false,
        }
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn an_ask_outlives_its_agent_s_tab() {
        let mut t = asked_of_the_next_group();
        let round = t.f().fix_round.as_ref().unwrap();
        assert!(round.asking().is_some(), "{:?}", t.said());
        // Its tab closes: the ask stays, and goes on counting down.
        t.engine.forget_pane(P, S, Stage::Build);
        t.engine.fixes_seen(P, S, rests(Presence::Gone));
        let ask = t.f().fix_round.as_ref().unwrap().asking().unwrap();
        // It says who makes the group now, whatever the fix switch.
        assert!(
            fix_round::choice::group_unanswered(t.f()).said() == "a fresh agent"
                && !t.f().fresh_fixes
        );
        // Put off, it waits for the user.
        t.act(Act::HoldFixGroup);
        t.engine.view.fixes.ask_wait = 1;
        t.engine.fixes_seen(P, S, rests(Presence::Gone));
        let held = t.f().fix_round.as_ref().unwrap().asking();
        assert!(held.is_some_and(|a| a.held));
        // Unanswered, and answered to keep the agent that is gone: a fresh
        // one makes the group.
        for answered in [false, true] {
            let mut t = asked_of_the_next_group();
            t.engine.forget_pane(P, S, Stage::Build);
            let f = t.engine.feature_mut(P, S).unwrap();
            let mut round = f.fix_round.take().unwrap().at(FixPhase::Fixing);
            round.group_asked(fix_round::GroupAsk { at: 0, ..ask });
            f.fix_round = Some(round);
            match answered {
                true => {
                    let (go, fresh) = (Go::Next, Some(false));
                    t.act(Act::FixesGo { go, fresh });
                }
                false => t.engine.fixes_seen(P, S, rests(Presence::Gone)),
            }
            let round = t.f().fix_round.as_ref().unwrap();
            assert_eq!(round.asking(), None, "{:?}", t.said());
            let last = round.trail.groups.last().unwrap();
            assert_eq!((last.group, last.run), (1, 5));
            assert_eq!((last.fresh, last.unanswered), (true, !answered));
        }
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn stopped_fixes_wait_since_they_stopped() {
        use crate::features::stages::agents::{GateKind, gate_of};
        let mut t = asked_of_the_next_group();
        let round = (t.engine.feature_mut(P, S).unwrap().fix_round.as_mut()).unwrap();
        (round.trail.written, round.asked) = (Some(400), 300);
        let blocked = FixesSeen {
            blocked: Some("no key".into()),
            ..rests(Presence::Here)
        };
        t.engine.fixes_seen(P, S, blocked);
        let (_, since, kind) = gate_of(t.f(), |_| None).unwrap();
        assert_eq!(kind, GateKind::FixesStopped);
        assert!(since > 400, "{since}");
    }

    /// Code review's round 1 made at once by the agent in `p1`, and over.
    fn over() -> Flow {
        let mut t = at(Stage::CodeReview);
        t.comment();
        t.act(FixStart::CodeReview { unplanned: true }.act(Some(false)));
        assert!(t.f().fix_round.is_some(), "{:?}", t.said());
        let log = build_log(&store::dir(None, P, S));
        let ticked = std::fs::read_to_string(&log).unwrap().replace("[ ]", "[x]");
        std::fs::write(&log, ticked).unwrap();
        t.engine.fixes_seen(P, S, with_left(&[]));
        assert_eq!(t.f().last_fix_round.as_ref().map(|r| r.n), Some(1));
        t
    }

    fn with_left(left: &[String]) -> FixesSeen {
        FixesSeen {
            left: left.to_vec(),
            ..rests(Presence::Here)
        }
    }

    fn send_again(t: &mut Flow, fresh: bool) {
        let (go, fresh) = (Go::Again, Some(fresh));
        t.act(Act::FixesGo { go, fresh });
        assert!(t.f().fix_round.is_some(), "{:?}", t.said());
    }

    #[test]
    fn a_round_sent_again_and_dropped_stays_on_code_reviews_page() {
        let mut t = over();
        let fixed = t.f().comment_fixes.clone();
        assert_eq!(fixed[0].made, ["C1"]);
        let log = || std::fs::read_to_string(build_log(&store::dir(None, P, S))).unwrap();
        let ticked = log();
        send_again(&mut t, false);
        assert!(log().contains("- [ ]"), "{}", log());
        // Its agent won't: nothing ticked, it stops.
        let left = t.f().fix_round.as_ref().unwrap().items.clone();
        let blocked = FixesSeen {
            blocked: Some("no key".into()),
            ..with_left(&left)
        };
        t.engine.fixes_seen(P, S, blocked);
        assert!(t.f().comment_fixes[0].made.is_empty());
        t.act(Act::DropFixPlan);
        assert_eq!(t.f().comment_fixes, fixed);
        assert_eq!(log(), ticked);
        // Its comments didn't come back: they are fixed.
        assert_eq!(t.comments(), 0);
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn a_round_sent_again_leaves_a_full_agent_for_a_fresh_one() {
        // Per group, no question, pressed or gone on by itself.
        for pressed in [true, false] {
            let mut t = over();
            t.engine.feature_mut(P, S).unwrap().fresh_fixes = true;
            t.agent_full();
            if pressed {
                let (go, fresh) = (Go::Again, None);
                t.act(Act::FixesGo { go, fresh });
            } else {
                assert!(t.engine.continue_fixes(P, S, false), "{:?}", t.said());
            }
            assert!(!t.asks());
            assert_eq!(t.f().runs[&Stage::Build].n, 5, "{:?}", t.said());
            let past = "past the 150k set for fixes: a fresh agent makes them";
            assert!(
                (t.f().history.iter()).any(|e| e.what.contains(past)),
                "{:?}",
                t.f().history
            );
        }
        // One agent: asked when pressed, kept when gerdr goes on by itself.
        let mut t = over();
        t.agent_full();
        let (go, fresh) = (Go::Again, None);
        t.act(Act::FixesGo { go, fresh });
        assert!(t.asks() && t.f().fix_round.is_none());
        assert!(t.engine.continue_fixes(P, S, false), "{:?}", t.said());
        assert_eq!(t.f().runs[&Stage::Build].n, 4);
    }

    #[test]
    fn a_round_sent_again_counts_its_groups_from_the_start() {
        let mut t = over();
        send_again(&mut t, false);
        assert_eq!(t.f().fix_round.as_ref().unwrap().trail.groups.len(), 1);
    }

    #[test]
    fn a_fresh_agent_is_told_whether_a_plan_was_approved() {
        let prompt = |t: &Flow| {
            let dir = store::dir(None, P, S).join("prompts");
            let mut files: Vec<_> = (std::fs::read_dir(dir).unwrap().flatten())
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with("build")
                })
                .collect();
            files.sort();
            std::fs::read_to_string(files.last().unwrap_or_else(|| panic!("{:?}", t.said())))
                .unwrap()
        };
        let approved = "fixes of the approved plan";
        let mut t = over();
        send_again(&mut t, true);
        let text = prompt(&t);
        assert!(
            !text.contains(approved) && text.contains("these review comments fixed"),
            "{text}"
        );
        let mut t = over();
        let round = t.engine.feature_mut(P, S).unwrap();
        round.last_fix_round.as_mut().unwrap().trail.unplanned = false;
        send_again(&mut t, true);
        let text = prompt(&t);
        assert!(text.contains(approved), "{text}");
    }
}
