//! Tests of what a ship run and a squash coming back decide
//! (`ship_model.rs`).

use super::*;
use crate::feature::{ShipDone, ship};
use crate::features::ship_model::{Shipped, SquashEnd, ship_steps, split_ship};
use crate::features::ship_page::{FINISHED_UNSHIPPED, NO_RETRO, ONLY_ONCE_MERGING};

fn at_ship() -> Feature {
    feature(
        "s",
        vec![repo("api", true), repo("web", true)],
        Stage::ALL.len() - 1,
    )
}

fn pr(repo: &str) -> Pr {
    Pr {
        repo: repo.into(),
        url: format!("https://x/{repo}/pull/1"),
    }
}

fn step(repo: &str, step: ShipStep) -> ShipDone {
    ShipDone {
        at: 3_000,
        repo: repo.into(),
        step,
        sha: None,
        url: None,
        undone: None,
    }
}

#[test]
fn a_base_waits_for_its_squash_one_merged_goes_with_the_rest() {
    let base = |repo: &str| Action::PushBase {
        repo: repo.into(),
        base: "main".into(),
    };
    let actions = vec![
        Action::Push { repo: "web".into() },
        Action::OpenPr {
            repo: "web".into(),
            base: "main".into(),
        },
        Action::Squash {
            repo: "api".into(),
            base: "main".into(),
        },
        base("api"),
        base("lib"),
    ];
    let (squash, prs, pushed) = split_ship(actions);
    assert_eq!(squash.len(), 2);
    assert!(squash.contains(&base("api")));
    assert!(prs.contains(&base("lib")));
    assert_eq!(prs.len(), 3);
    assert_eq!(pushed, vec!["web".to_owned()]);
}

#[test]
fn a_failed_ship_keeps_what_ran_and_says_why() {
    let mut f = at_ship();
    let ran = ship::Ran {
        done: vec![step("api", ShipStep::Push)],
        ..Default::default()
    };
    let out = f.shipped(
        3_000,
        None,
        false,
        vec![],
        ran,
        Err(("no gh".into(), vec![pr("api")])),
    );
    assert_eq!(
        out,
        Shipped::Failed {
            why: "no gh".into()
        }
    );
    assert_eq!(f.shipping.prs, vec![pr("api")]);
    assert!(f.shipping.steps.iter().any(|d| d.step == ShipStep::Push));
    assert_eq!(
        f.shipping.problem.as_ref().map(|p| p.why.as_str()),
        Some("no gh")
    );
    assert_eq!(f.current(), Some(Stage::Ship));
}

#[test]
fn only_a_merged_base_says_it_pushed() {
    let mut f = at_ship();
    let ran = ship::Ran {
        done: vec![step("api", ShipStep::PushBase)],
        ..Default::default()
    };
    let Shipped::BasePushed { text } = f.shipped(3_000, None, false, vec![], ran, Ok(vec![]))
    else {
        panic!("not a base pushed");
    };
    assert_eq!(text, "Pushed the base of api for \u{201c}Feature s\u{201d}");
    assert_eq!(f.current(), Some(Stage::Ship));
}

#[test]
fn a_reviews_pull_requests_say_what_went_and_what_waits() {
    use crate::feature::{Kind, pr::PullRef};
    let mut f = at_ship();
    let pull = |repo: &str, number| PullRef {
        repo: repo.into(),
        number,
        head_ref: format!("{repo}-fix"),
        base_ref: "dev".into(),
        head_sha: "old0000".into(),
        remote: Some(crate::feature::pr::Remote {
            at: 1,
            head_sha: "old0000".into(),
            base_ref: "dev".into(),
            state: "OPEN".into(),
            checks: Vec::new(),
        }),
        ..PullRef::default()
    };
    f.kind = Kind::PrReview(vec![pull("api", 12), pull("web", 13)]);
    let ran = ship::Ran {
        done: vec![
            ShipDone {
                sha: Some("new1234567".into()),
                ..step("api", ShipStep::PushPr)
            },
            step("api", ShipStep::MergePr),
        ],
        waiting: vec![13],
        ..Default::default()
    };
    let out = f.shipped(3_000, None, false, vec![], ran, Ok(vec![]));
    assert_eq!(
        out,
        Shipped::Opened {
            text: "\u{201c}Feature s\u{201d}: pushed to api-fix at new1234; merged #12 into dev; #13 waits for its checks: Ship merges it once they pass".into(),
            done: false
        }
    );
    // Its fixes are its head on GitHub now; a review's Ship isn't its end.
    assert_eq!(f.pull_of("api").unwrap().head_sha, "new1234567");
    assert!(f.pull_of("api").unwrap().moved().is_none());
    assert!(f.ship_done("api", ShipStep::MergePr).is_some());
    assert_eq!(f.current(), Some(Stage::Ship));
}

#[test]
fn a_squash_alone_waits_to_merge() {
    let mut f = at_ship();
    let out = f.shipped(3_000, None, true, vec![], ship::Ran::default(), Ok(vec![]));
    assert_eq!(out, Shipped::SquashOnly);
    assert_eq!(f.current(), Some(Stage::Ship));
}

#[test]
fn all_prs_open_tick_ship_unless_a_squash_follows() {
    let mut f = at_ship();
    let out = f.shipped(
        3_000,
        Some("p"),
        false,
        vec!["api".into()],
        ship::Ran::default(),
        Ok(vec![pr("api")]),
    );
    assert_eq!(
        out,
        Shipped::Opened {
            text: "Opened 1 pull request for \u{201c}Feature s\u{201d}".into(),
            done: true
        }
    );
    assert_eq!(f.current(), None);
    assert_eq!(f.shipping.pushed, vec!["api".to_owned()]);
    let mut g = at_ship();
    let out = g.shipped(
        3_000,
        None,
        true,
        vec![],
        ship::Ran::default(),
        Ok(vec![pr("web")]),
    );
    assert!(matches!(out, Shipped::Opened { done: false, .. }));
    assert_eq!(g.current(), Some(Stage::Ship));
}

#[test]
fn a_reviews_own_pull_request_open_leaves_finishing_to_the_review() {
    let mut f = at_ship();
    f.kind = crate::feature::Kind::PrReview(vec![crate::feature::pr::PullRef {
        repo: "api".into(),
        number: 12,
        ..Default::default()
    }]);
    let out = f.shipped(
        3_000,
        Some("p"),
        false,
        vec!["web".into()],
        ship::Ran::default(),
        Ok(vec![pr("web")]),
    );
    assert!(matches!(out, Shipped::Opened { done: false, .. }));
    assert_eq!(f.current(), Some(Stage::Ship));
    assert_eq!(f.shipping.prs, vec![pr("web")]);
}

#[test]
fn prs_open_already_count_as_updated() {
    let mut f = at_ship();
    f.shipping.prs = vec![pr("api")];
    let out = f.shipped(
        3_000,
        None,
        false,
        vec![],
        ship::Ran::default(),
        Ok(vec![pr("api"), pr("web")]),
    );
    let Shipped::Opened { text, .. } = out else {
        panic!("not opened");
    };
    assert_eq!(
        text,
        "Opened 1 and updated 1 pull requests for \u{201c}Feature s\u{201d}"
    );
    assert_eq!(f.shipping.prs.len(), 2);
}

#[test]
fn renamed_records_move_the_marks_onto_the_new_code() {
    let mut f = at_ship();
    for mark in f.marks.values_mut() {
        mark.patch = Some("old".into());
    }
    let ran = ship::Ran {
        renumbered: vec![("api".into(), "0003".into(), "0004".into())],
        patch: Some("new".into()),
        ..Default::default()
    };
    f.shipped(3_000, Some("old"), false, vec![], ran, Ok(vec![pr("api")]));
    let ship_mark = f.marks.get(&Stage::Ship).and_then(|m| m.patch.as_deref());
    assert_eq!(ship_mark, Some("new"));
    assert!(f.marks.values().all(|m| m.patch.as_deref() == Some("new")));
}

#[test]
fn a_whole_squash_marks_its_bases_to_push() {
    let mut f = at_ship();
    let squash = vec![
        Action::Squash {
            repo: "api".into(),
            base: "main".into(),
        },
        Action::PushBase {
            repo: "api".into(),
            base: "main".into(),
        },
    ];
    let done = ship::Squashed {
        went: vec![("api".into(), "sha1".into())],
        failed: None,
        hooked: vec![(
            "api".into(),
            ship::Hooked {
                files: vec!["a.rs".into()],
                layout: true,
            },
        )],
        renumbered: vec![],
    };
    let SquashEnd { hooked, failed } = f.squashed(3_000, &squash, done);
    assert_eq!(failed, None);
    assert_eq!(hooked.len(), 1);
    assert!(hooked[0].1);
    assert!(
        hooked[0]
            .0
            .starts_with("\u{201c}Feature s\u{201d}: A commit hook reformatted 1 file")
    );
    assert_eq!(f.shipping.squash_at, Some(3_000));
    assert_eq!(f.shipping.squash_repos, vec!["api".to_owned()]);
    assert_eq!(f.shipping.push_base, vec!["api".to_owned()]);
}

#[test]
fn a_squash_that_stops_keeps_those_squashed_as_merged() {
    let mut f = at_ship();
    let done = ship::Squashed {
        went: vec![("api".into(), "sha1".into())],
        failed: Some(("web".into(), "conflict".into())),
        hooked: vec![],
        renumbered: vec![],
    };
    let SquashEnd { failed, .. } = f.squashed(3_000, &[], done);
    assert_eq!(
        failed.as_deref(),
        Some("Couldn't squash \u{201c}Feature s\u{201d} into the base of web: conflict")
    );
    assert!(
        f.shipping
            .steps
            .iter()
            .any(|d| d.repo == "api" && d.step == ShipStep::Merge)
    );
    assert_eq!(f.shipping.squash_at, None);
    assert!(f.shipping.problem.is_some());
}

/// What merges everything (no repository left to ship).
fn merges_all() -> ship::ShipCheck {
    ship::ShipCheck::default()
}

/// What can't be read: nothing is known to merge.
fn unread() -> ship::ShipCheck {
    ship::ShipCheck {
        unread: true,
        ..Default::default()
    }
}

#[test]
fn finishing_needs_an_open_feature_at_ship() {
    let mut f = feature("s", vec![repo("api", true)], 2);
    assert_eq!(f.finish_ship(5_000, false), None);
    assert_eq!(f.current(), Some(Stage::ALL[2]));
    let mut f = at_ship();
    f.status = Status::Done;
    assert_eq!(f.finish_ship(5_000, false), None);
    let mut f = at_ship();
    let text = f.finish_ship(5_000, false).unwrap();
    assert_eq!(
        text,
        "\u{201c}Feature s\u{201d} is shipped: every step ticked ran"
    );
    assert!(f.marks.contains_key(&Stage::Ship));
    assert_ne!(f.marks[&Stage::Ship].note, FINISHED_UNSHIPPED);
}

#[test]
fn finishing_unshipped_notes_its_mark() {
    let mut f = at_ship();
    let text = f.finish_ship(5_000, true).unwrap();
    assert_eq!(text, "\u{201c}Feature s\u{201d} finished without shipping");
    assert_eq!(f.marks[&Stage::Ship].note, FINISHED_UNSHIPPED);
    assert!(f.history.iter().any(|e| e.what == FINISHED_UNSHIPPED));
}

#[test]
fn removing_worktrees_unticks_once_not_all_merge() {
    let mut f = at_ship();
    f.ship_plan.remove_worktrees = true;
    assert!(!f.settle_ship_plan(&merges_all()));
    assert!(f.ship_plan.remove_worktrees);
    assert!(f.settle_ship_plan(&unread()));
    assert!(!f.ship_plan.remove_worktrees);
    assert!(!f.settle_ship_plan(&unread()));
}

#[test]
fn remove_is_refused_until_everything_merges() {
    let mut f = at_ship();
    let check = unread();
    assert_eq!(
        f.tick_ship_after(ShipAfter::Remove, Some(&check)),
        Err(ONLY_ONCE_MERGING)
    );
    assert_eq!(
        f.tick_ship_after(ShipAfter::Remove, None),
        Err(ONLY_ONCE_MERGING)
    );
    assert!(!f.ship_plan.remove_worktrees);
    let check = merges_all();
    assert_eq!(f.tick_ship_after(ShipAfter::Remove, Some(&check)), Ok(()));
    assert!(f.ship_plan.remove_worktrees);
    assert_eq!(f.tick_ship_after(ShipAfter::Remove, Some(&check)), Ok(()));
    assert!(!f.ship_plan.remove_worktrees);
}

#[test]
fn no_retro_is_said_when_the_worktrees_go() {
    let f = || {
        let mut f = at_ship();
        f.ship_plan.remove_worktrees = true;
        f
    };
    let asked = Asked {
        actions: vec![Action::Squash {
            repo: "api".into(),
            base: "main".into(),
        }],
        patch: None,
    };
    let check = merges_all();
    let (steps, squashes) = ship_steps(&f(), &asked, Some(&check), None, true);
    assert!(squashes);
    assert_eq!(steps.last().map(String::as_str), Some(NO_RETRO));
    assert!(steps.iter().any(|s| s.starts_with("Then its worktrees")));
    // Retro off, or worktrees not going: none said.
    let (steps, _) = ship_steps(&f(), &asked, Some(&check), None, false);
    assert!(!steps.iter().any(|s| s == NO_RETRO));
    let (steps, _) = ship_steps(&f(), &asked, Some(&unread()), None, true);
    assert!(!steps.iter().any(|s| s == NO_RETRO));
    // One repository: its steps don't name it.
    let pr = Asked {
        actions: vec![Action::Push { repo: "api".into() }],
        patch: None,
    };
    let (steps, squashes) = ship_steps(&f(), &pr, None, None, true);
    assert!(!squashes);
    assert!(!steps[0].contains(" of api"));
}
