//! Tests of what a click and a hover on the feature tab come to
//! (`tab_model.rs`).

use super::*;
use crate::features::stages::manual_test::Outcome;
use crate::features::tab_model::{ClickFacts, TabEffect, note_owns};

fn panel_on(f: &Feature, stage: Stage) -> FeaturePanel {
    let mut panel = FeaturePanel::default();
    panel.pick(f, stage);
    panel
}

fn click(
    panel: &mut FeaturePanel,
    f: &Feature,
    hit: FeatureTabHit,
    facts: ClickFacts,
) -> (Option<PanelOutcome>, Vec<TabEffect>) {
    panel.click(hit, f, facts)
}

#[test]
fn a_node_shows_its_stage_with_the_rail_keeping_the_keys() {
    let f = feature("f", vec![repo("api", true)], 4);
    let mut panel = FeaturePanel {
        keys: true,
        ..FeaturePanel::default()
    };
    let got = click(
        &mut panel,
        &f,
        FeatureTabHit::Node(1),
        ClickFacts::default(),
    );
    assert_eq!(got, (None, vec![]));
    assert_eq!(panel.page_stage(&f), Stage::Plan);
    assert_eq!(panel.focus, TabArea::Stages);
    assert!(!panel.keys);
    // Work running goes to its stage's page; a row with no node stays.
    let running = || ClickFacts {
        running: vec![(None, Job::Read), (Some(3), Job::Read)],
        ..ClickFacts::default()
    };
    click(&mut panel, &f, FeatureTabHit::Running(0), running());
    assert_eq!(panel.page_stage(&f), Stage::Plan);
    click(&mut panel, &f, FeatureTabHit::Running(1), running());
    assert_eq!(panel.page_stage(&f), Stage::Build);
}

#[test]
fn a_repository_chip_unfolds_the_rows_once_and_takes_the_keyboard() {
    let f = feature("f", vec![repo("api", true), repo("web", true)], 4);
    let mut panel = FeaturePanel::default();
    let got = click(
        &mut panel,
        &f,
        FeatureTabHit::Repo(1),
        ClickFacts::default(),
    );
    assert_eq!(got, (None, vec![TabEffect::FindSources]));
    assert!(panel.expanded);
    assert_eq!((panel.focus, panel.repo), (TabArea::Repos, 1));
    let got = click(
        &mut panel,
        &f,
        FeatureTabHit::Repo(0),
        ClickFacts::default(),
    );
    assert_eq!(got, (None, vec![]));
    assert!(panel.expanded);
    // The chevron folds them, reading nothing.
    let got = click(
        &mut panel,
        &f,
        FeatureTabHit::ToggleRepos,
        ClickFacts::default(),
    );
    assert_eq!(got, (None, vec![]));
    assert!(!panel.expanded);
    let got = click(
        &mut panel,
        &f,
        FeatureTabHit::ToggleRepos,
        ClickFacts::default(),
    );
    assert_eq!(got, (None, vec![TabEffect::FindSources]));
}

#[test]
fn the_menu_and_the_review_buttons_end_the_click() {
    let f = feature("f", vec![repo("api", true)], 4);
    let mut panel = FeaturePanel::default();
    let (_, effects) = click(
        &mut panel,
        &f,
        FeatureTabHit::Button(0),
        ClickFacts::default(),
    );
    assert_eq!(effects, vec![TabEffect::OpenMenu]);
    assert!(effects[0].ends());
    let (_, effects) = click(
        &mut panel,
        &f,
        FeatureTabHit::ReviewButton(2),
        ClickFacts::default(),
    );
    assert!(effects.iter().any(TabEffect::ends));
    let (_, effects) = click(
        &mut panel,
        &f,
        FeatureTabHit::CopyCode(1),
        ClickFacts::default(),
    );
    assert_eq!(effects, vec![TabEffect::Copy(1)]);
    assert!(!effects[0].ends());
}

#[test]
fn agent_picks_wait_while_the_keys_list_shows() {
    let f = feature("f", vec![repo("api", true)], 4);
    let chips = || ClickFacts {
        chips: vec!["Claude".into(), "Codex".into()],
        ..ClickFacts::default()
    };
    let mut panel = FeaturePanel {
        keys: true,
        ..FeaturePanel::default()
    };
    let hit = FeatureTabHit::AgentPick(Stage::Build, 1);
    assert_eq!(click(&mut panel, &f, hit, chips()).0, None);
    let model = FeatureTabHit::AgentModel(Stage::Build);
    assert_eq!(click(&mut panel, &f, model, chips()).0, None);
    panel.keys = false;
    let picked = PanelOutcome::PickAgent(Stage::Build, "Codex".into());
    assert_eq!(click(&mut panel, &f, hit, chips()).0, Some(picked));
    let off = FeatureTabHit::AgentPick(Stage::Build, 2);
    assert_eq!(click(&mut panel, &f, off, chips()).0, None);
    let model = click(&mut panel, &f, model, chips()).0;
    assert_eq!(model, Some(PanelOutcome::PickModel(Stage::Build)));
}

#[test]
fn milestone_choice_is_builds_on_its_page_and_the_fixes_elsewhere() {
    let f = feature("f", vec![repo("api", true)], 6);
    let mut panel = panel_on(&f, Stage::Build);
    let hit = FeatureTabHit::AgentChoice(chrome::ChoiceOf::Milestones, 1);
    let got = click(&mut panel, &f, hit, ClickFacts::default()).0;
    assert_eq!(got, Some(PanelOutcome::FreshMilestones(true)));
    let mut panel = panel_on(&f, Stage::CodeReview);
    let got = click(
        &mut panel,
        &f,
        FeatureTabHit::AgentChoice(chrome::ChoiceOf::Fixes, 0),
        ClickFacts::default(),
    )
    .0;
    assert_eq!(got, Some(PanelOutcome::FreshFixes(false)));
}

#[test]
fn a_ship_row_takes_the_keyboard_and_a_route_row_acts_only_on_its_segments() {
    let f = feature("f", vec![repo("api", true)], 8);
    let ship = || ClickFacts {
        ship: vec![
            ShipRow::Route {
                repo: "api".into(),
                route: Route::ALL[0],
            },
            ShipRow::After(ShipAfter::Remove),
        ],
        ..ClickFacts::default()
    };
    let mut panel = FeaturePanel::default();
    assert_eq!(
        click(&mut panel, &f, FeatureTabHit::ShipRow(0), ship()).0,
        None
    );
    assert_eq!((panel.focus, panel.finding), (TabArea::Findings, 0));
    let route = click(&mut panel, &f, FeatureTabHit::ShipRoute(0, 2), ship()).0;
    assert_eq!(
        route,
        Some(PanelOutcome::ShipRoute("api".into(), Route::ALL[2]))
    );
    let after = click(&mut panel, &f, FeatureTabHit::ShipRow(1), ship()).0;
    assert_eq!(after, Some(PanelOutcome::ShipAfter(ShipAfter::Remove)));
    assert_eq!(panel.finding, 1);
    // A row gone: nothing, the keyboard where it was.
    assert_eq!(
        click(&mut panel, &f, FeatureTabHit::ShipRow(5), ship()).0,
        None
    );
    assert_eq!(panel.finding, 1);
}

#[test]
fn prev_and_next_go_round_the_listed_features() {
    let f = feature("b", vec![repo("api", true)], 4);
    let slugs = || ClickFacts {
        slugs: vec!["a".into(), "b".into(), "c".into()],
        ..ClickFacts::default()
    };
    let mut panel = FeaturePanel::default();
    let prev = click(&mut panel, &f, FeatureTabHit::Prev, slugs()).0;
    assert_eq!(prev, Some(PanelOutcome::Show("a".into())));
    let next = click(&mut panel, &f, FeatureTabHit::Next, slugs()).0;
    assert_eq!(next, Some(PanelOutcome::Show("c".into())));
}

#[test]
fn a_page_button_on_a_card_selects_the_card_and_waits_for_the_keys_list() {
    let f = feature("f", vec![repo("api", true)], 4);
    let view = history_view();
    let cards: Vec<chrome::FindingCard> = cards_of(&view).into_iter().cloned().collect();
    let (at, button) = (cards.iter().enumerate())
        .find_map(|(at, c)| Some((at, *c.buttons.first()?)))
        .expect("a card with a button");
    let facts = || ClickFacts {
        cards: cards.clone(),
        actions: vec![PanelOutcome::Tick; button + 1],
        ..ClickFacts::default()
    };
    let mut panel = FeaturePanel {
        keys: true,
        ..FeaturePanel::default()
    };
    let hit = FeatureTabHit::PageButton(button);
    assert_eq!(click(&mut panel, &f, hit, facts()).0, None);
    assert_eq!((panel.focus, panel.finding), (TabArea::Findings, at));
    panel.keys = false;
    assert_eq!(
        click(&mut panel, &f, hit, facts()).0,
        Some(PanelOutcome::Tick)
    );
}

#[test]
fn a_fold_folds_a_card_else_a_criterion_row() {
    let f = feature("f", vec![repo("api", true)], 4);
    let mut card = cards_of(&history_view())[0].clone();
    card.collapsed = true;
    let facts = || ClickFacts {
        cards: vec![card.clone()],
        rows_open: vec![false, true],
        ..ClickFacts::default()
    };
    let mut panel = FeaturePanel::default();
    let got = click(&mut panel, &f, FeatureTabHit::Fold(0), facts()).0;
    assert_eq!(got, Some(PanelOutcome::FoldCard(0, true)));
    let got = click(&mut panel, &f, FeatureTabHit::Fold(1), facts()).0;
    assert_eq!(got, Some(PanelOutcome::FoldCriterion(1, false)));
    assert_eq!(
        click(&mut panel, &f, FeatureTabHit::Fold(2), facts()).0,
        None
    );
}

#[test]
fn a_note_owns_its_cards_buttons_only() {
    let criterion = CardNote::Criterion(2);
    assert!(note_owns(
        &PanelOutcome::Manual(Outcome::Write(2)),
        &criterion
    ));
    assert!(!note_owns(
        &PanelOutcome::Manual(Outcome::Write(1)),
        &criterion
    ));
    let finding = CardNote::Item {
        of: ItemOf::Finding,
        id: "f1".into(),
        accept: false,
        saved: false,
    };
    assert!(note_owns(
        &PanelOutcome::CommentFinding("f1".into()),
        &finding
    ));
    assert!(!note_owns(
        &PanelOutcome::CommentFinding("f2".into()),
        &finding
    ));
    let ask = PanelOutcome::OnSuggestion("f1".into(), ItemAct::Comment);
    assert!(!note_owns(&ask, &finding));
    let suggestion = CardNote::Item {
        of: ItemOf::Suggestion,
        id: "f1".into(),
        accept: false,
        saved: false,
    };
    assert!(note_owns(&ask, &suggestion));
    assert!(!note_owns(&PanelOutcome::Tick, &suggestion));
}

#[test]
fn tips_say_what_the_tab_does_and_its_key() {
    let f = feature("f", vec![repo("api", true)], 4);
    let view = view_of(&f, &PanelState::default());
    let panel = panel_on(&f, Stage::Build);
    let tip = |hit| panel.tip(hit, &f, &view, &[], || None);
    assert_eq!(
        tip(FeatureTabHit::Node(8)),
        Some(Stage::Ship.about().to_owned())
    );
    let done = tip(FeatureTabHit::Node(0)).unwrap();
    assert_ne!(done, Stage::Discover.about());
    assert_eq!(
        tip(FeatureTabHit::Prev).as_deref(),
        Some("Previous feature (Ctrl+PgUp)")
    );
    assert_eq!(tip(FeatureTabHit::Search(chrome::SearchPart::Field)), None);
    assert_eq!(
        tip(FeatureTabHit::AgentChoice(chrome::ChoiceOf::Milestones, 0)).as_deref(),
        Some("One agent keeps its chat through all milestones")
    );
    // The fixes' choice says its own, whatever page the tab is on.
    let fixes = tip(FeatureTabHit::AgentChoice(chrome::ChoiceOf::Fixes, 1)).unwrap();
    assert!(fixes.contains("each fix group"), "{fixes}");
    let toggle = tip(FeatureTabHit::ToggleRepos).unwrap();
    assert_eq!(toggle.starts_with("Hide"), view.expanded);
    let model = tip(FeatureTabHit::AgentModel(Stage::Build)).unwrap();
    assert!(
        model.starts_with("The model its next start uses;"),
        "{model}"
    );
    let effort = tip(FeatureTabHit::AgentEffort(Stage::Build)).unwrap();
    assert!(effort.starts_with("The effort its next start uses, for that session only;"));
    assert_eq!(tip(FeatureTabHit::Tab), None);
    // A fold's tip reads its row; with no row, none.
    assert_eq!(tip(FeatureTabHit::Fold(0)), None);
}
