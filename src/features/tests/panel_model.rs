//! Tests of what the feature panel decides on its own data
//! (`panel_model.rs`).

use super::*;
use crate::features::panel_model::{Guarded, KeyEffect, Synced, TickStep};

fn on(slug: &str) -> Option<(String, String)> {
    Some(("acme".to_owned(), slug.to_owned()))
}

#[test]
fn sync_parks_the_panel_left_and_shows_it_again_as_it_was() {
    let features = Features::default();
    let mut tab = FeatureTab::default();
    assert_eq!(tab.sync(&features, None), Synced::Same);
    let shown = Synced::Shown {
        project: "acme".into(),
        slug: "a".into(),
        fresh: true,
    };
    assert_eq!(tab.sync(&features, on("a")), shown);
    assert_eq!(tab.shown.get("acme").map(String::as_str), Some("a"));
    assert_eq!(tab.sync(&features, on("a")), Synced::Same);
    let panel = tab.panel.as_mut().unwrap();
    panel.focus = TabArea::Repos;
    panel.rail_keys = true;
    panel.sources = vec![RepoSource {
        project: None,
        name: "acme".into(),
        finding: Finding::Looking,
    }];
    assert_eq!(tab.sync(&features, None), Synced::Left);
    assert!(tab.panel.is_none());
    // Another feature's tab: a new panel; back on the first, as it was.
    tab.sync(&features, on("b"));
    assert_eq!(tab.shown.get("acme").map(String::as_str), Some("b"));
    let back = tab.sync(&features, on("a"));
    assert_eq!(
        back,
        Synced::Shown {
            project: "acme".into(),
            slug: "a".into(),
            fresh: false,
        }
    );
    let panel = tab.panel.as_ref().unwrap();
    assert_eq!(panel.focus, TabArea::Repos);
    // Coming to show, its review has the keys.
    assert!(!panel.rail_keys);
    assert!(tab.parked.contains_key(&("acme".into(), "b".into())));
}

#[test]
fn a_key_onto_the_repositories_reveals_the_one_with_the_keyboard() {
    let mut panel = FeaturePanel::default();
    let before = panel.before_key();
    assert_eq!(panel.after_key(before), vec![]);
    panel.focus = TabArea::Repos;
    assert_eq!(panel.after_key(before), vec![KeyEffect::RevealRepo]);
    let before = panel.before_key();
    assert_eq!(panel.after_key(before), vec![]);
    panel.repo = 1;
    assert_eq!(panel.after_key(before), vec![KeyEffect::RevealRepo]);
}

#[test]
fn a_key_on_the_cards_settles_the_search_the_way_it_went_and_reveals() {
    let mut panel = FeaturePanel {
        focus: TabArea::Findings,
        finding: 3,
        ..FeaturePanel::default()
    };
    let before = panel.before_key();
    assert_eq!(
        panel.after_key(before),
        vec![KeyEffect::SettleCriteria { back: false }]
    );
    panel.finding = 2;
    assert_eq!(
        panel.after_key(before),
        vec![
            KeyEffect::SettleCriteria { back: true },
            KeyEffect::RevealFinding
        ]
    );
    panel.finding = 4;
    assert_eq!(
        panel.after_key(before),
        vec![
            KeyEffect::SettleCriteria { back: false },
            KeyEffect::RevealFinding
        ]
    );
}

#[test]
fn unfolding_the_repositories_reads_their_sources() {
    let mut panel = FeaturePanel::default();
    let before = panel.before_key();
    panel.expanded = true;
    assert_eq!(panel.after_key(before), vec![KeyEffect::FindSources]);
    let before = panel.before_key();
    panel.expanded = false;
    assert_eq!(panel.after_key(before), vec![]);
}

#[test]
fn walking_the_rail_leaves_the_keys_on_it() {
    let mut panel = FeaturePanel::default();
    let before = panel.before_key();
    panel.after_key(before);
    assert!(!panel.rail_keys);
    panel.stage = Some(Stage::CodeReview);
    panel.after_key(before);
    assert!(panel.rail_keys);
}

#[test]
fn tick_step_approves_files_and_reads_bound_stages_first() {
    let step = |done| feature("f", vec![repo("api", true)], done).tick_step();
    assert_eq!(step(0), Some(TickStep::Approve(Stage::Discover)));
    assert_eq!(step(5), Some(TickStep::ReadAndTick(Stage::AiReview)));
    assert_eq!(step(Stage::ALL.len()), None);
    for (done, stage) in Stage::ALL.into_iter().enumerate() {
        let want = match stage {
            Stage::AiReview => TickStep::ReadAndTick(stage),
            _ if needs(stage).is_some() => TickStep::Approve(stage),
            _ if stage.bound() => TickStep::ReadAndTick(stage),
            _ => TickStep::Tick,
        };
        assert_eq!(step(done), Some(want), "{stage:?}");
    }
}

#[test]
fn what_changes_a_feature_written_elsewhere_takes_it_over_first() {
    use PanelOutcome as O;
    assert_eq!(O::Tick.guard(false), Guarded::Run(O::Tick));
    assert_eq!(O::Tick.guard(true), Guarded::TakeFirst(Some(O::Tick)));
    assert_eq!(O::TakeOver.guard(true), Guarded::TakeFirst(None));
    assert_eq!(O::CopyPath.guard(true), Guarded::Run(O::CopyPath));
    assert_eq!(O::StopSandbox.guard(true), Guarded::Run(O::StopSandbox));
}

fn home_source(names: &[&str]) -> RepoSource {
    RepoSource {
        project: None,
        name: "acme".into(),
        finding: Finding::Found(root(names)),
    }
}

#[test]
fn found_repos_keep_the_selected_row() {
    let f = feature("f", vec![repo("api", true)], 0);
    let mut panel = FeaturePanel {
        expanded: true,
        sources: vec![home_source(&["api", "web"])],
        ..FeaturePanel::default()
    };
    panel.select_repo(&f, "web");
    assert_eq!(panel.repo, 1);
    panel.repo_pick = Some(0);
    let focus = panel.focus;
    // docs comes before web: web stays selected, its button picked.
    panel.found_repos(&f, &None, Finding::Found(root(&["api", "docs", "web"])));
    assert_eq!(panel.repo, 2);
    assert_eq!((panel.repo_pick, panel.focus), (Some(0), focus));
}

#[test]
fn found_repos_of_an_unknown_source_are_dropped() {
    let f = feature("f", vec![repo("api", true)], 0);
    let mut panel = FeaturePanel {
        sources: vec![home_source(&["api"])],
        ..FeaturePanel::default()
    };
    let before = panel.sources.clone();
    panel.found_repos(&f, &Some("ops".into()), Finding::Failed("gone".into()));
    assert_eq!(panel.sources, before);
}
