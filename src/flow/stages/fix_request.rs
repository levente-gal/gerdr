//! How each stage starts a fix round, tried through the commands a client
//! sends.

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
        },
        features::{
            fixtures,
            stages::{
                agents::{Pick, stage_pick},
                code_review::COMMENTS,
                fix::FixStart,
            },
        },
        flow::{
            Act, Version,
            engine::{Effect, Engine, Fake, Seen},
        },
        git::repos::review::{self, Comment, Review},
        github::{ci::CiState, state},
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
                    (
                        Stage::CodeReview,
                        FixStart::CodeReview {
                            text: String::new(),
                            unplanned,
                        },
                    ),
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
            t.act(start.act());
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
                (round.n, round.stage, round.phase),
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
            t.act(start.act());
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
            t.act(start.act());
            assert_eq!(t.f().status, Status::Open, "{start:?}");
            assert_eq!(t.f().current(), Some(Stage::Ship));
            assert_eq!(t.f().fix_round.as_ref().map(|r| r.stage), Some(Stage::Ship));
            // Dropped, it stays open there.
            t.act(Act::DropFixPlan);
            assert_eq!(t.f().current(), Some(Stage::Ship));
        }
    }
}
