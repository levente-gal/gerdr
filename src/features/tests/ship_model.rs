//! Tests of what a ship run and a squash coming back decide
//! (`ship_model.rs`).

use super::*;
use crate::feature::{ShipDone, ship};
use crate::features::ship_model::{Shipped, SquashEnd, split_ship};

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
