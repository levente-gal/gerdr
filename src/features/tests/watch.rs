//! Tests of what a probe coming back, the code read and a squash merged
//! decide (`probed.rs`).

use super::*;
use crate::feature::{manual::Criterion, manual::ManualTest};
use crate::features::probed::{CodeIs, Merged, ProbeEffect};

/// `f` with every mark on the code `patch`.
fn on(mut f: Feature, patch: &str) -> Feature {
    for mark in f.marks.values_mut() {
        mark.patch = Some(patch.to_owned());
    }
    f
}

fn key() -> (String, String) {
    ("acme".to_owned(), "f".to_owned())
}

#[test]
fn code_read_as_marked_holds_and_other_code_sends_it_back() {
    let mut f = on(feature("f", vec![repo("api", true)], 5), "a");
    assert_eq!(f.code_read("a", 3_000), CodeIs::Holds { saved: false });
    assert_eq!(
        f.code_read("b", 3_000),
        CodeIs::Changed {
            stage: Stage::Build,
            own: false,
            pr: false
        }
    );
    assert!(!f.marks.contains_key(&Stage::Build));
    // A done feature shipped: its marks stay.
    let mut done = on(feature("f", vec![repo("api", true)], 9), "a");
    done.status = Status::Done;
    assert_eq!(done.code_read("b", 3_000), CodeIs::Holds { saved: false });
}

#[test]
fn code_read_waits_for_an_agents_merges_and_drops_a_spent_carry() {
    let mut f = on(feature("f", vec![repo("api", true)], 5), "a");
    f.shipping.resolving = Some(feature::Resolving {
        at: 2_000,
        repos: Vec::new(),
        agent: "claude".into(),
        pane: None,
        n: 1,
        planning: false,
        nudged: false,
    });
    assert_eq!(f.code_read("b", 3_000), CodeIs::Merging);
    assert!(f.marks.contains_key(&Stage::Build));
    // Only planning: no merge is under way.
    f.shipping.resolving.as_mut().unwrap().planning = true;
    f.carry = Some(1);
    assert_eq!(f.code_read("a", 3_000), CodeIs::Holds { saved: true });
    assert_eq!(f.carry, None);
}

#[test]
fn code_read_keeps_the_marks_of_fixes_manual_test_asked_for() {
    let mut f = on(feature("f", vec![repo("api", true)], 7), "a");
    assert_eq!(f.current(), Some(Stage::ManualTest));
    f.carry = Some(1);
    assert_eq!(f.code_read("b", 3_000), CodeIs::FixesLanded);
    assert_eq!(f.marks[&Stage::Build].patch.as_deref(), Some("b"));
}

#[test]
fn criteria_changed_send_a_tried_manual_test_back() {
    let criteria = [Criterion {
        id: "AC-1".into(),
        title: "Exports".into(),
        text: "Then it exports".into(),
        comment: false,
    }];
    let tested = || {
        let mut f = feature("f", vec![repo("api", true)], 8);
        f.manual = Some(ManualTest::default());
        f
    };
    let mut f = tested();
    assert!(f.criteria_read(&criteria, 3_000));
    assert!(!f.marks.contains_key(&Stage::ManualTest));
    // Ticked plainly, with no results kept: it stays.
    let mut plain = tested();
    plain.manual = None;
    assert!(!plain.criteria_read(&criteria, 3_000));
    // No criteria read: nothing to go by.
    assert!(!tested().criteria_read(&[], 3_000));
    // Not passed yet: nothing to undo.
    let mut before = tested();
    before.marks.remove(&Stage::ManualTest);
    assert!(!before.criteria_read(&criteria, 3_000));
}

#[test]
fn a_squash_merged_finishes_ship_or_is_logged_once_shipped() {
    let squashing = |done| {
        let mut f = feature("f", vec![repo("api", true), repo("web", true)], done);
        f.shipping.squash_at = Some(2_500);
        f.shipping.squash_repos = vec!["api".into(), "web".into()];
        f.shipping.push_base = vec!["api".into()];
        f
    };
    let mut f = squashing(8);
    let Some(Merged {
        finishing,
        title,
        bases,
        local,
    }) = f.squash_merged(3_000, Some("p"))
    else {
        panic!("not merged");
    };
    assert!(finishing);
    assert_eq!(title, "Feature f");
    assert_eq!(bases.iter().map(Repo::key).collect::<Vec<_>>(), ["api"]);
    assert_eq!(
        local.as_deref(),
        Some(
            "\u{201c}Feature f\u{201d}: Only here, not on origin: main of web; \
             Push on Ship's page sends it"
        )
    );
    assert!(f.marks.contains_key(&Stage::Ship));
    assert_eq!(f.shipping.squash_at, None);
    // Merged again: no squash going.
    assert_eq!(f.squash_merged(3_100, None), None);
    // Shipped already: a later squash is logged, Ship stays as it was.
    let mut later = squashing(9);
    later.status = Status::Done;
    later.shipping.squash_at = Some(2_500);
    let merged = later.squash_merged(3_000, None).unwrap();
    assert!(!merged.finishing);
    // Before Ship, a squash finishes nothing.
    assert_eq!(squashing(5).squash_merged(3_000, None), None);
}

#[test]
fn an_open_features_probe_reads_its_code_then_asks_what_waited() {
    let mut features = Features::default();
    let mut jobs = FeatureJobs::default();
    let effects = features.probed(&key(), probe(None), true, &mut jobs);
    assert_eq!(
        effects,
        [
            ProbeEffect::ReselectCard,
            ProbeEffect::BasesRead {
                was: Default::default(),
                sits: Default::default()
            },
            ProbeEffect::RoundsRead {
                heads: BTreeMap::new(),
                at: 0
            },
            ProbeEffect::CodeIs("p1".into()),
            ProbeEffect::Summary,
        ]
    );
    // Ship waited for it: asked once.
    jobs.ship_waits.insert(key());
    let merged = Probe {
        merged: true,
        ..probe(None)
    };
    let effects = features.probed(&key(), merged, true, &mut jobs);
    assert_eq!(
        effects[effects.len() - 3..],
        [
            ProbeEffect::Merged(Some("p1".into())),
            ProbeEffect::Summary,
            ProbeEffect::AskShip
        ]
    );
    assert!(jobs.ship_waits.is_empty());
    // Probed again first: what waits waits for that one.
    jobs.ship_waits.insert(key());
    features.probes.get_mut(&key()).unwrap().again = true;
    let effects = features.probed(&key(), probe(None), true, &mut jobs);
    assert_eq!(effects.last(), Some(&ProbeEffect::ProbeAgain));
    assert!(jobs.ship_waits.contains(&key()));
    // The code not read: nothing of it to go by.
    let unread = Probe {
        reading: Err("no git".into()),
        ..probe(None)
    };
    let effects = features.probed(&key(), unread, true, &mut jobs);
    assert_eq!(
        effects[..2],
        [ProbeEffect::ReselectCard, ProbeEffect::Summary]
    );
    assert_eq!(features.probes[&key()].logged.as_deref(), Some("no git"));
}

#[test]
fn a_probe_keeps_what_it_did_not_read_this_time() {
    let mut features = Features::default();
    let mut jobs = FeatureJobs::default();
    let read = Probe {
        prs: Some(BTreeMap::new()),
        ..probe(None)
    };
    features.probes.entry(key()).or_default().running = true;
    features.probed(&key(), read, true, &mut jobs);
    features.probed(&key(), probe(None), true, &mut jobs);
    let probed = &features.probes[&key()];
    assert!(!probed.running);
    assert_eq!(probed.last.as_ref().unwrap().prs, Some(BTreeMap::new()));
}

#[test]
fn a_finished_features_probe_is_for_its_tab_and_what_it_ships_more() {
    let mut features = Features::default();
    let mut jobs = FeatureJobs::default();
    features.probes.entry(key()).or_default().again = true;
    assert_eq!(
        features.probed(&key(), probe(None), false, &mut jobs),
        [ProbeEffect::ClearBaseProblem, ProbeEffect::ReselectCard]
    );
    assert!(!features.probes[&key()].again);
    jobs.ship_waits.insert(key());
    let merged = Probe {
        merged: true,
        ..probe(None)
    };
    assert_eq!(
        features.probed(&key(), merged, false, &mut jobs)[2],
        ProbeEffect::ShipsMore {
            merged: true,
            patch: Some("p1".into()),
            ask: true
        }
    );
    assert!(jobs.ship_waits.is_empty());
}

#[test]
fn a_probe_from_the_daemon_crosses_the_wire_and_shows_the_github_state() {
    let mut features = Features::default();
    let read = Probe {
        prs: Some(BTreeMap::new()),
        ..probe(None)
    };
    let wire = |p: Probe| serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    features.took_probe(&key(), wire(read.clone()));
    assert_eq!(features.probes[&key()].last.as_ref(), Some(&read));
    // The next one didn't ask GitHub: the pull requests read stay.
    features.took_probe(&key(), wire(probe(None)));
    assert_eq!(
        features.probes[&key()].last.as_ref().unwrap().prs,
        Some(BTreeMap::new())
    );
    // The project's GitHub state has them now (ADR 0033).
    let (project, slug) = key();
    let read = crate::github::state::FeatureGithub {
        prs: BTreeMap::from([("api".to_owned(), Err("gone".to_owned()))]),
        ..Default::default()
    };
    let state = BTreeMap::from([(slug, read.clone())]);
    features.took_github(&project, Some(&state));
    assert_eq!(
        features.probes[&key()].last.as_ref().unwrap().prs,
        Some(read.prs)
    );
    features.took_github(&project, None);
    assert_eq!(features.probes[&key()].last.as_ref().unwrap().prs, None);
}
