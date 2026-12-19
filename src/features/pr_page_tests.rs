use super::{tests::feature, tests::repo, *};
use crate::feature::{
    Kind,
    pr::{PullRef, Remote},
};

/// A review of pull request 12 at AI review, its worktree at `abc1234…`.
fn review() -> Feature {
    let mut f = feature("pr-12", vec![repo("api", true)], 5);
    f.kind = Kind::PrReview(vec![PullRef {
        repo: "api".into(),
        host: "github.com".into(),
        slug: "o/api".into(),
        number: 12,
        url: "https://github.com/o/api/pull/12".into(),
        author: "bob".into(),
        base_ref: "main".into(),
        head_ref: "fix".into(),
        head_sha: "abc1234567".into(),
        ..PullRef::default()
    }]);
    f
}

fn github(f: &mut Feature, head: &str, state: &str) {
    let Some(pull) = f.pulls_mut().first_mut() else {
        unreachable!()
    };
    pull.take_remote(Remote {
        at: 1_900,
        head_sha: head.into(),
        base_ref: "main".into(),
        state: state.into(),
        checks: Vec::new(),
    });
}

fn card(page: &chrome::StagePage) -> (&CheckLine, Vec<&str>) {
    page.sections
        .iter()
        .find_map(|s| match s {
            PageSection::File {
                name,
                state,
                buttons,
            } if name == "Pull request #12" => {
                let labels = (buttons.iter())
                    .map(|i| page.buttons[*i].label.as_str())
                    .collect();
                Some((state, labels))
            }
            _ => None,
        })
        .expect("the pull request's card")
}

fn page_of(f: &Feature, stage: Stage) -> chrome::StagePage {
    let mut actions = page_actions(f, stage, RowCtx::default());
    with_pull_actions(&mut actions, f, stage, RowCtx::default());
    stage_page(f, stage, &PanelState::default(), &actions, 2_000)
}

#[test]
fn its_card_says_whose_it_is_and_opens_it() {
    let f = review();
    let page = page_of(&f, Stage::AiReview);
    let (state, buttons) = card(&page);
    assert_eq!(state.text, "by @bob · fix into main · at abc1234");
    assert_eq!(buttons, vec![FIX_HERE, EDIT_PULLS, OPEN_PULL]);
    let ctx = RowCtx::default();
    assert_ne!(
        page_enter(&f, Stage::AiReview, ctx),
        Some(PanelOutcome::UpdatePrHead)
    );
    assert_eq!(feature_agents_gate(&f), None);
}

#[test]
fn each_pull_request_has_its_card() {
    let mut f = review();
    f.repos.push(repo("web", true));
    let Kind::PrReview(pulls) = &mut f.kind else {
        unreachable!()
    };
    pulls.push(PullRef {
        repo: "web".into(),
        number: 13,
        url: "https://github.com/o/web/pull/13".into(),
        author: "bob".into(),
        head_sha: "abc1234567".into(),
        ..PullRef::default()
    });
    let page = page_of(&f, Stage::AiReview);
    let cards: Vec<(&str, Vec<&str>)> = (page.sections.iter())
        .filter_map(|s| match s {
            PageSection::File { name, buttons, .. } if name.starts_with("Pull request") => {
                let labels = buttons.iter().map(|i| page.buttons[*i].label.as_str());
                Some((name.as_str(), labels.collect()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        cards,
        vec![
            (
                "Pull request #12 \u{b7} api",
                vec![FIX_HERE, EDIT_PULLS, OPEN_PULL]
            ),
            ("Pull request #13 \u{b7} web", vec![OPEN_PULL]),
        ]
    );
    // The second moving is new commits for the whole review.
    let Some(pull) = f.pulls_mut().get_mut(1) else {
        unreachable!()
    };
    pull.take_remote(Remote {
        at: 1_900,
        head_sha: "fff0000999".into(),
        state: "OPEN".into(),
        ..Remote::default()
    });
    let ctx = RowCtx::default();
    assert_eq!(
        page_enter(&f, Stage::AiReview, ctx),
        Some(PanelOutcome::UpdatePrHead)
    );
}

#[test]
fn new_commits_on_github_wait_for_enter() {
    let mut f = review();
    github(&mut f, "fff0000999", "OPEN");
    let ctx = RowCtx::default();
    assert_eq!(
        page_enter(&f, Stage::AiReview, ctx),
        Some(PanelOutcome::UpdatePrHead)
    );
    let page = page_of(&f, Stage::AiReview);
    let (state, buttons) = card(&page);
    assert_eq!(state.tone, CheckTone::Blocker);
    assert!(
        state.text.contains("at fff0000, reviewed at abc1234"),
        "{}",
        state.text
    );
    // Update to new head, the primary, is on the page's bar.
    assert_eq!(buttons, vec![FIX_HERE, EDIT_PULLS, OPEN_PULL]);
    assert_eq!(page.primary, Some(0));
    assert_eq!(page.buttons[0].label, UPDATE_HEAD);
    assert_eq!(
        pull_tip(&f, Stage::AiReview, &page, 0).as_deref(),
        Some("Fetch the new commits and review them, from Verify on (Enter)")
    );
    // A done stage's page only says so: Enter there goes elsewhere.
    let page = page_of(&f, Stage::Build);
    assert_eq!(card(&page).1, vec![FIX_HERE, EDIT_PULLS, OPEN_PULL]);
    assert_eq!(
        feature_agents_gate(&f),
        Some((
            Stage::AiReview,
            1_900,
            crate::features::stages::agents::GateKind::NewHead
        ))
    );
}

#[test]
fn a_merged_one_is_to_finish() {
    let mut f = review();
    github(&mut f, "fff0000999", "MERGED");
    let ctx = RowCtx::default();
    assert_eq!(
        page_enter(&f, Stage::AiReview, ctx),
        Some(PanelOutcome::FinishReview)
    );
    let page = page_of(&f, Stage::AiReview);
    let (state, buttons) = card(&page);
    assert!(state.text.starts_with("merged on GitHub"), "{}", state.text);
    // Finish, the primary, is on the page's bar.
    assert_eq!(buttons, vec![OPEN_PULL]);
    let primary = page.primary.map(|i| page.buttons[i].label.as_str());
    assert_eq!(primary, Some("Finish\u{2026}"));
    assert_eq!(
        pull_tip(&f, Stage::AiReview, &page, page.primary.unwrap_or(0)).as_deref(),
        Some("Finish the review: nothing is posted (Enter)")
    );
    assert_eq!(
        feature_agents_gate(&f),
        Some((
            Stage::AiReview,
            1_900,
            crate::features::stages::agents::GateKind::PrEnded { merged: true }
        ))
    );
}

fn with_checks(f: &mut Feature, states: &[crate::github::ci::CiState]) {
    let Some(pull) = f.pulls_mut().first_mut() else {
        unreachable!()
    };
    let checks = (states.iter().enumerate())
        .map(|(k, state)| crate::feature::pr::CiCheck {
            name: format!("job {k}"),
            state: *state,
            link: Some(format!("https://github.com/o/api/actions/runs/5/job/{k}")),
        })
        .collect();
    pull.take_remote(Remote {
        at: 1_900,
        head_sha: "abc1234567".into(),
        base_ref: "main".into(),
        state: "OPEN".into(),
        checks,
    });
}

#[test]
fn its_ci_is_its_verify_shown_on_ship_and_its_card() {
    use crate::github::ci::CiState::{Failed, Passed, Running};
    let mut f = review();
    if let Some(mark) = f.marks.get_mut(&Stage::Verify) {
        mark.by = crate::feature::pr::BY.into();
    }
    let ctx = RowCtx {
        on_head: true,
        ..RowCtx::default()
    };
    let verify = |f: &Feature| {
        node_mark(
            f,
            Stage::Verify,
            ctx,
            &LineState::from(&PanelState::default()),
        )
    };
    with_checks(&mut f, &[Passed, Running]);
    assert!(!pr_ci_failed(&f));
    assert_eq!(verify(&f), NodeMark::Done);
    with_checks(&mut f, &[Passed, Failed]);
    assert!(pr_ci_failed(&f));
    assert_eq!(verify(&f), NodeMark::Failed);
    // Verified here since its code changed here: its own checks say.
    let mut here = f.clone();
    if let Some(mark) = here.marks.get_mut(&Stage::Verify) {
        mark.by = "gerdr".into();
    }
    assert_eq!(verify(&here), NodeMark::Done);
    let sections = ci_sections(&f, ctx, &[]);
    assert!(matches!(&sections[0], PageSection::Lines { label, lines }
        if label == "GitHub checks" && lines[1].text == "job 1: failed"));
    // Ship's page lists them above what goes.
    while f.current() != Some(Stage::Ship) {
        f.tick(1, "you", None);
    }
    let page = stage_page(&f, Stage::Ship, &PanelState::default(), &[], 2_000);
    assert!(
        page.sections
            .iter()
            .any(|s| matches!(s, PageSection::Lines { label, .. }
        if label == "GitHub checks"))
    );
}

#[test]
fn only_its_head_clean_counts_as_at_it() {
    let f = review();
    let reading = |head: &str, dirty: &[&str]| {
        Ok(crate::feature::patch::Reading {
            heads: [("api".to_owned(), head.to_owned())].into(),
            dirty: dirty.iter().map(|d| (*d).to_owned()).collect(),
            ..Default::default()
        })
    };
    assert!(on_head(&f, Some(&reading("abc1234567", &[]))));
    assert!(!on_head(&f, Some(&reading("abc1234567", &["api"]))));
    assert!(!on_head(&f, Some(&reading("fff", &[]))));
    assert!(!on_head(&f, None));
    let plain = feature("x", vec![repo("api", true)], 4);
    assert!(!on_head(&plain, Some(&reading("abc1234567", &[]))));
}

#[test]
fn its_findings_are_to_comment_on_github() {
    use crate::feature::review_import::{AiReview, Finding as F};
    let mut f = review();
    assert_eq!(
        crate::feature::agents::run_needs(&f, Stage::AiReview).map(|n| n.template),
        Some("pr-review")
    );
    let finding = |id: &str, state| F {
        id: id.into(),
        title: id.into(),
        state,
        ..F::default()
    };
    f.review = Some(AiReview {
        n: 1,
        posts: true,
        findings: vec![
            finding("r1-1", FindingState::Open),
            finding("r1-2", FindingState::Fix),
        ],
        ..AiReview::default()
    });
    assert!(f.posts_review());
    assert_eq!(f.review.as_ref().unwrap().open(), 1);
    let items = items(&f, Stage::AiReview);
    let open = items.iter().find(|i| i.id() == "r1-1").copied().unwrap();
    let page = CardPage {
        decides: true,
        posts: true,
    };
    let labels: Vec<String> = (item_buttons(open, page).into_iter())
        .map(|(b, _)| b.label)
        .collect();
    assert!(labels.contains(&"Comment".to_owned()), "{labels:?}");
    let wanted = items.iter().find(|i| i.id() == "r1-2").copied().unwrap();
    assert_eq!(item_card(wanted, false, &[], true).state, "to comment");
    // Its own: fixed by an agent, as a feature's.
    let Some(pull) = f.pulls_mut().first_mut() else {
        unreachable!()
    };
    pull.mine = true;
    assert!(!f.posts_review());
}

#[test]
fn its_manual_test_failures_go_with_the_review() {
    use crate::features::stages::manual_test::Outcome;
    let mut f = review();
    for stage in [Stage::AiReview, Stage::CodeReview] {
        f.tick(1, "you", None);
        assert!(f.is_done(stage));
    }
    let ctx = RowCtx {
        criteria: 2,
        manual: feature::manual::Counts {
            passed: 1,
            failed: 1,
            ..Default::default()
        },
        ..RowCtx::default()
    };
    let actions = page_actions(&f, Stage::ManualTest, ctx);
    let labels: Vec<&str> = actions.iter().map(|(b, _)| b.label.as_str()).collect();
    assert!(
        !labels.contains(&"Make fixes") && !labels.contains(&"Plan fixes"),
        "{labels:?}"
    );
    let done = actions
        .iter()
        .find(|(b, _)| b.label == "Mark done")
        .unwrap();
    assert_eq!(done.1, PanelOutcome::Manual(Outcome::MarkPassed));
    assert_eq!(done.0.style, ButtonStyle::Primary);
    // Its own goes to Build to fix, as a feature's does.
    let Some(pull) = f.pulls_mut().first_mut() else {
        unreachable!()
    };
    pull.mine = true;
    let labels: Vec<String> = (page_actions(&f, Stage::ManualTest, ctx).into_iter())
        .map(|(b, _)| b.label)
        .collect();
    assert!(labels.contains(&"Make fixes".to_owned()), "{labels:?}");
}

/// `review()` at Ship, its review stages done.
fn at_ship() -> Feature {
    let mut f = review();
    while f.current() != Some(Stage::Ship) {
        f.tick(1, "you", None);
    }
    f
}

#[test]
fn ship_submits_the_review() {
    use crate::feature::pr_submit::{Event, Posted};
    let mut f = at_ship();
    let head = RowCtx {
        on_head: true,
        ..RowCtx::default()
    };
    // Nothing to post: approve it.
    assert_eq!(
        page_enter(&f, Stage::Ship, head),
        Some(PanelOutcome::SubmitReview(Event::Approve))
    );
    assert_eq!(
        submit_line(&f, head).as_deref(),
        Some("nothing to post: approve, or finish")
    );
    let with = RowCtx {
        comments: 2,
        ..head
    };
    assert_eq!(
        page_enter(&f, Stage::Ship, with),
        Some(PanelOutcome::SubmitReview(Event::Comment))
    );
    assert_eq!(submit_line(&f, with).as_deref(), Some("2 comments to post"));
    let mut actions = page_actions(&f, Stage::Ship, with);
    with_pull_actions(&mut actions, &f, Stage::Ship, with);
    let labels: Vec<&str> = actions.iter().map(|(b, _)| b.label.as_str()).collect();
    for want in [
        "Comment\u{2026}",
        "Approve\u{2026}",
        "Request changes\u{2026}",
        "Edit text",
    ] {
        assert!(labels.contains(&want), "{want}: {labels:?}");
    }
    assert!(!labels.contains(&"Push\u{2026}"));
    let ctrl = |shift| ModifiersState {
        ctrl: true,
        shift,
        ..ModifiersState::default()
    };
    assert_eq!(
        submit_key(&f, &ctrl(false), Keysym::Return),
        Some(PanelOutcome::SubmitReview(Event::Approve))
    );
    assert_eq!(
        submit_key(&f, &ctrl(true), Keysym::Return),
        Some(PanelOutcome::SubmitReview(Event::RequestChanges))
    );
    assert_eq!(
        submit_key(&f, &ctrl(false), Keysym::e),
        Some(PanelOutcome::EditSummary)
    );
    // Submitted, nothing new: finish.
    f.shipping.reviews.push(Posted {
        repo: "api".into(),
        at: 1,
        event: Event::RequestChanges,
        url: "https://github.com/o/api/pull/12#pullrequestreview-1".into(),
        commit: "abc1234567".into(),
        inline: 2,
        in_body: 1,
        flattened: false,
    });
    assert_eq!(
        page_enter(&f, Stage::Ship, head),
        Some(PanelOutcome::FinishReview)
    );
    let page = page_of(&f, Stage::Ship);
    assert!(
        page.sections
            .iter()
            .any(|s| matches!(s, PageSection::Lines { label, lines }
        if label == "Submitted" && lines[0].text.starts_with("requested changes")))
    );
    // Finished, Ship left unticked: Finish is gone, not a dead button.
    f.status = Status::Done;
    assert_eq!(page_enter(&f, Stage::Ship, head), None);
    assert_eq!(stage_button(&f, Stage::Ship, head), None);
}

/// `at_ship()` fixed here, with a repository of its own, web, no pull
/// request behind it.
fn with_own() -> Feature {
    let mut f = at_ship();
    let Some(pull) = f.pulls_mut().first_mut() else {
        unreachable!()
    };
    pull.fix_here = true;
    f.repos.push(repo("web", true));
    f
}

#[test]
fn its_own_repositories_ship_as_a_features_do() {
    use crate::feature::pr_submit::Event;
    let f = with_own();
    assert!(f.ships_own());
    assert!(!at_ship().ships_own());
    // Its own repository, moved and changed, keeps it at the head reviewed.
    let reading = Ok(crate::feature::patch::Reading {
        heads: [
            ("api".to_owned(), "abc1234567".to_owned()),
            ("web".to_owned(), "fff".to_owned()),
        ]
        .into(),
        dirty: vec!["web".to_owned()],
        ..Default::default()
    });
    assert!(on_head(&f, Some(&reading)));
    // Ship runs what is ticked first, fixes not on GitHub yet too; the
    // review is posted after.
    let own = RowCtx {
        on_head: true,
        ship_left: 2,
        comments: 1,
        ..RowCtx::default()
    };
    let moved = RowCtx {
        on_head: false,
        ..own
    };
    assert_eq!(page_enter(&f, Stage::Ship, moved), Some(PanelOutcome::Ship));
    assert_eq!(page_enter(&f, Stage::Ship, own), Some(PanelOutcome::Ship));
    assert_eq!(submit_line(&f, own).as_deref(), Some("2 steps to ship"));
    let blocked = RowCtx {
        ship_left: 0,
        ship_blocked: true,
        ..own
    };
    assert_eq!(
        page_enter(&f, Stage::Ship, blocked),
        Some(PanelOutcome::Ship)
    );
    let shipped = RowCtx {
        ship_left: 0,
        ..own
    };
    assert_eq!(
        page_enter(&f, Stage::Ship, shipped),
        Some(PanelOutcome::SubmitReview(Event::Comment))
    );
    // Its check not back yet: what is left is unknown, so Ship stays the
    // way on, not Finish.
    let checking = RowCtx {
        ship_checking: true,
        comments: 0,
        ..shipped
    };
    assert_eq!(
        page_enter(&f, Stage::Ship, checking),
        Some(PanelOutcome::Ship)
    );
    let mut held = page_actions(&f, Stage::Ship, checking);
    with_pull_actions(&mut held, &f, Stage::Ship, checking);
    assert!(held.iter().any(|(_, o)| *o == PanelOutcome::Ship));
    assert!(!held.iter().any(|(_, o)| *o == PanelOutcome::FinishReview));
    // Its buttons: shipping, its summary written and edited, the review's
    // text apart.
    let mut actions = page_actions(&f, Stage::Ship, own);
    with_pull_actions(&mut actions, &f, Stage::Ship, own);
    let has = |o: PanelOutcome| actions.iter().any(|(_, x)| *x == o);
    assert!(has(PanelOutcome::Ship));
    // No finishing while a step ticked is left.
    assert!(!has(PanelOutcome::FinishReview));
    assert!(has(PanelOutcome::WriteSummary));
    assert!(has(PanelOutcome::EditOwnSummary));
    assert!(has(PanelOutcome::EditSummary));
    let mut reviewed = page_actions(&at_ship(), Stage::Ship, own);
    with_pull_actions(&mut reviewed, &at_ship(), Stage::Ship, own);
    assert!(
        !reviewed
            .iter()
            .any(|(_, o)| *o == PanelOutcome::WriteSummary)
    );
    // The review keeps its chords; its own repositories' summary has its own.
    let keys = ship_keys(&f, own, None, None);
    let chord = |c: &str| {
        keys.iter()
            .find(|k| k.chord == c)
            .map(|k| k.outcome.clone())
    };
    assert_eq!(chord("Ctrl+Alt+E"), Some(PanelOutcome::EditOwnSummary));
    // Enter is Ship: it has no other key.
    assert_eq!(chord("Ctrl+Alt+S"), None);
    let all = ModifiersState {
        ctrl: true,
        alt: true,
        shift: true,
        ..ModifiersState::default()
    };
    assert!(crate::ui::key_table::is(
        "Ctrl+Alt+Shift+Enter",
        &all,
        Keysym::Return
    ));
    assert_eq!(chord("Ctrl+E"), None);
    let ctrl = ModifiersState {
        ctrl: true,
        ..ModifiersState::default()
    };
    assert_eq!(
        submit_key(&f, &ctrl, Keysym::e),
        Some(PanelOutcome::EditSummary)
    );
    // A feature's page has neither of a review's.
    let plain = feature("x", vec![repo("api", true)], 7);
    let keys = ship_keys(&plain, RowCtx::default(), None, None);
    assert!(!keys.iter().any(|k| k.chord.starts_with("Ctrl+Alt+")));
}

#[test]
fn ones_own_ships_then_finishes() {
    let mut f = at_ship();
    let Some(pull) = f.pulls_mut().first_mut() else {
        unreachable!()
    };
    pull.mine = true;
    let moved = RowCtx {
        ship_left: 1,
        ..RowCtx::default()
    };
    assert_eq!(page_enter(&f, Stage::Ship, moved), Some(PanelOutcome::Ship));
    let head = RowCtx {
        on_head: true,
        ..RowCtx::default()
    };
    assert_eq!(
        page_enter(&f, Stage::Ship, head),
        Some(PanelOutcome::FinishReview)
    );
    let mut actions = page_actions(&f, Stage::Ship, head);
    with_pull_actions(&mut actions, &f, Stage::Ship, head);
    let labels: Vec<&str> = actions.iter().map(|(b, _)| b.label.as_str()).collect();
    assert!(!labels.contains(&"Approve\u{2026}"), "{labels:?}");
    assert!(labels.contains(&"Comment\u{2026}"));
    let ctrl = ModifiersState {
        ctrl: true,
        ..ModifiersState::default()
    };
    // GitHub takes no approval of one's own.
    assert_eq!(submit_key(&f, &ctrl, Keysym::Return), None);
}

#[test]
fn someone_elses_can_be_fixed_here_and_shipped() {
    let mut f = at_ship();
    let head = RowCtx {
        on_head: true,
        ..RowCtx::default()
    };
    // Commented: the card offers to fix it here.
    let mut actions = page_actions(&f, Stage::AiReview, head);
    with_pull_actions(&mut actions, &f, Stage::AiReview, head);
    assert!(
        actions
            .iter()
            .any(|(b, o)| b.label == FIX_HERE && *o == PanelOutcome::FixHere)
    );
    assert!(f.posts_review());
    let Some(pull) = f.pulls_mut().first_mut() else {
        unreachable!()
    };
    pull.fix_here = true;
    pull.head_repo = "o/api".into();
    assert!(!f.posts_review());
    let page = page_of(&f, Stage::AiReview);
    let (state, buttons) = card(&page);
    assert!(state.text.ends_with("fixing here"), "{}", state.text);
    assert_eq!(buttons, vec![COMMENT_INSTEAD, EDIT_PULLS, OPEN_PULL]);
    // Fixed here: Ship pushes them, then it finishes without a review.
    let left = RowCtx {
        ship_left: 1,
        ..RowCtx::default()
    };
    assert_eq!(page_enter(&f, Stage::Ship, left), Some(PanelOutcome::Ship));
    assert_eq!(
        page_enter(&f, Stage::Ship, head),
        Some(PanelOutcome::FinishReview)
    );
    assert_eq!(submit_line(&f, left).as_deref(), Some("1 step to ship"));
    let mut actions = page_actions(&f, Stage::Ship, left);
    with_pull_actions(&mut actions, &f, Stage::Ship, left);
    let labels: Vec<&str> = actions.iter().map(|(b, _)| b.label.as_str()).collect();
    assert!(
        labels.contains(&"Ship\u{2026}") && labels.contains(&"Approve\u{2026}"),
        "{labels:?}"
    );
    assert!(!labels.contains(&"Push\u{2026}"), "{labels:?}");
    assert!(!labels.contains(&"Finish\u{2026}"), "{labels:?}");
}

fn feature_agents_gate(
    f: &Feature,
) -> Option<(Stage, u64, crate::features::stages::agents::GateKind)> {
    crate::features::stages::agents::gate_of(f, |_| None)
}

#[test]
fn a_review_ended_before_ship_closes_from_where_it_ended() {
    let mut f = review();
    f.status = Status::Done;
    f.dir = std::env::temp_dir().join(format!("gerdr-ended-close-{}", std::process::id()));
    std::fs::create_dir_all(&f.dir).unwrap();
    let at = f.current().expect("an unticked stage");
    assert_ne!(at, Stage::Ship);
    let close = |stage: Stage| {
        let page = page_of(&f, stage);
        let mut actions = page_actions(&f, stage, RowCtx::default());
        with_pull_actions(&mut actions, &f, stage, RowCtx::default());
        let row = page.sections.iter().find_map(|s| match s {
            PageSection::ShipGroup(g) if g.head == "Afterwards" => g
                .steps
                .iter()
                .find(|r| r.label == "Close the workspace")
                .cloned(),
            _ => None,
        });
        row.map(|row| actions[row.button.expect("its button")].1.clone())
    };
    assert_eq!(close(at), Some(PanelOutcome::CloseShipped));
    assert_eq!(close(Stage::Ship), None);
    std::fs::remove_dir_all(&f.dir).unwrap();
}

#[test]
fn each_pull_request_with_commits_here_has_its_push() {
    let mut f = at_ship();
    f.repos.push(repo("web", true));
    let Kind::PrReview(pulls) = &mut f.kind else {
        unreachable!()
    };
    pulls.push(PullRef {
        repo: "web".into(),
        number: 13,
        url: "https://github.com/o/web/pull/13".into(),
        head_ref: "web-fix".into(),
        head_sha: "abc1234567".into(),
        ..PullRef::default()
    });
    for pull in f.pulls_mut() {
        pull.fix_here = true;
    }
    // Read: only web's worktree moved off its head.
    let reading = crate::feature::patch::Reading {
        heads: [
            ("api".to_owned(), "abc1234567".to_owned()),
            ("web".to_owned(), "fff".to_owned()),
        ]
        .into(),
        ..Default::default()
    };
    let numbers = |r| f.unpushed(r).iter().map(|p| p.number).collect::<Vec<_>>();
    assert_eq!(numbers(Some(&reading)), vec![13]);
    // Not read yet: both may have commits to push, each by its own branch.
    assert_eq!(numbers(None), vec![12, 13]);
    // Ship's check has a row for each: its fixes to push, and its merge.
    let check = crate::feature::ship::ShipCheck {
        pulls: vec![
            pull_check(&f, "api", 12, false),
            pull_check(&f, "web", 13, true),
        ],
        ..Default::default()
    };
    let probe = super::tests::probe(Some(check));
    let rows = crate::features::ship_page::ship_rows(&f, Some(&probe));
    let step = |repo: &str, step| ShipRow::Step {
        repo: repo.into(),
        step,
    };
    assert_eq!(
        rows,
        vec![
            step("api", ShipStep::MergePr),
            step("web", ShipStep::PushPr),
            step("web", ShipStep::MergePr),
        ]
    );
}

/// Reviewed pull request `number` of `f`'s repository `key` as Ship's
/// check finds it, its fixes made here when `ahead`.
fn pull_check(f: &Feature, key: &str, number: u64, ahead: bool) -> crate::feature::ship::PullCheck {
    let pull = f.pull_of(key).expect("its pull request");
    crate::feature::ship::PullCheck {
        key: key.into(),
        number,
        head_ref: pull.head_ref.clone(),
        base_ref: pull.base_ref.clone(),
        ahead,
        open: true,
        no_push: None,
        no_merge: None,
    }
}

#[test]
fn a_finished_review_reopens_at_ship_for_new_commits() {
    let mut f = at_ship();
    // Finished before Ship was marked: read again, it is.
    f.status = Status::Done;
    f.version = 4;
    assert!(f.migrate(9));
    assert!(f.is_done(Stage::Ship));
    let head = RowCtx {
        on_head: true,
        ..RowCtx::default()
    };
    assert_eq!(stage_button(&f, Stage::Ship, head), Some("Reopen"));
    assert!(f.untick(Stage::Ship, 10));
    assert_eq!(f.status, Status::Open);
    // New commits on GitHub: the review moves to them.
    github(&mut f, "def5678901", "OPEN");
    assert_eq!(
        page_enter(&f, Stage::Ship, RowCtx::default()),
        Some(PanelOutcome::UpdatePrHead)
    );
}

#[test]
fn a_review_from_before_at_verify_goes_on_at_ai_review() {
    let mut f = feature("pr-12", vec![repo("api", true)], 4);
    f.kind = review().kind;
    if let Some(build) = f.marks.get_mut(&Stage::Build) {
        build.patch = Some("p1".into());
    }
    f.version = 5;
    assert_eq!(f.current(), Some(Stage::Verify));
    assert!(f.migrate(9));
    assert_eq!(f.current(), Some(Stage::AiReview));
    assert_eq!(f.marks[&Stage::Verify].patch.as_deref(), Some("p1"));
    assert_eq!(f.stale("p1"), None);
    // A feature keeps its Verify.
    let mut plain = feature("x", vec![repo("api", true)], 4);
    plain.version = 5;
    plain.migrate(9);
    assert_eq!(plain.current(), Some(Stage::Verify));
}

#[test]
fn a_web_client_posts_and_finishes_a_review_as_the_desktop_asks() {
    use crate::feature::pr_submit::Event;
    let mut f = review();
    github(&mut f, "fff0000999", "MERGED");
    let (project, slug) = (f.project.clone(), f.slug.clone());
    let mut view = crate::flow::view::View::default();
    view.features.all.insert(project.clone(), vec![f]);
    let store = crate::projects::Store::default();
    let press = |view: &crate::flow::view::View, outcome| {
        view.web_press(&store, &project, &slug, &outcome, "")
    };
    match press(&view, PanelOutcome::FinishReview) {
        Press::Ask {
            title, acts, go, ..
        } => {
            assert!(title.starts_with("Finish"), "{title}");
            assert_eq!(go, "Finish");
            assert_eq!(acts, vec![crate::flow::Act::FinishReview]);
        }
        other => panic!("{other:?}"),
    }
    // Not at Ship yet: said why, as the desktop's warning.
    match press(&view, PanelOutcome::SubmitReview(Event::Approve)) {
        Press::Refused(why) => assert!(why.contains("first"), "{why}"),
        other => panic!("{other:?}"),
    }
    // An open one isn't finished.
    let open = review();
    view.features.all.insert(project.clone(), vec![open]);
    assert!(matches!(
        press(&view, PanelOutcome::FinishReview),
        Press::Refused(_)
    ));
}
