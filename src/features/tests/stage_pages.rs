//! Tests of the stage pages' cards, the rail, rounds and drafts.

use super::*;

/// Shipped with only its push, a feature can open its pull request later:
/// the push shows as done on its card, the pull request as a tick box,
/// and the page offers to ship what is left.
#[test]
fn a_shipped_feature_ships_more_from_its_page() {
    use crate::feature::{RepoPlan, ShipDone};
    let dir = std::env::temp_dir().join(format!("gerdr-ship-more-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut api = repo("api", true);
    api.worktree = dir.clone();
    let mut f = feature("s", vec![api], Stage::ALL.len());
    f.status = Status::Done;
    f.ship_ran(ShipDone {
        at: 1_900,
        repo: "api".into(),
        step: ShipStep::Push,
        sha: Some("3f9c2a1deadbeef".into()),
        url: None,
        undone: None,
    });
    f.ship_plan
        .repos
        .insert("api".into(), RepoPlan::new(Route::Pr));
    assert!(f.ships() && f.ships_more());
    let mut found = check(&[], &["api"], &[]).unwrap();
    found.repos[0].head = Some("3f9c2a1deadbeef".into());
    let p = probe(Some(found));
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    assert_eq!(
        ship_rows(&f, Some(&p)).len(),
        2,
        "its way, and the pull request"
    );
    let ctx = RowCtx {
        ship_left: 1,
        ship_read: true,
        ..RowCtx::default()
    };
    let actions = page_actions(&f, Stage::Ship, ctx);
    assert_eq!(actions[0].0.label, "Ship 1 step\u{2026}");
    assert_eq!(actions[0].1, PanelOutcome::Ship);
    let page = stage_page(&f, Stage::Ship, &state, &actions, 2_000);
    assert_eq!(
        page.sections[0],
        lines(
            "Ship check",
            vec![line("Shipped: 1 step ticked to run", CheckTone::Ready)]
        )
    );
    // Its Check again button under the check.
    assert!(matches!(&page.sections[1], PageSection::Toolbar { groups } if groups[0].1.len() == 1));
    assert!(matches!(page.sections[2], PageSection::Recap(_)));
    let Some(PageSection::ShipGroup(group)) = page.sections.get(3) else {
        panic!("no card: {:?}", page.sections);
    };
    let steps: Vec<(&str, bool)> = (group.steps.iter())
        .map(|s| (s.label.as_str(), s.done))
        .collect();
    assert_eq!(
        steps,
        [
            ("Pushed feature/s to origin", true),
            ("Open a pull request into main", false)
        ]
    );
    assert_eq!(
        group.steps[0].detail.as_ref().map(|d| d.text.as_str()),
        Some("1m ago \u{b7} 3f9c2a1")
    );
    let card = group.card.as_ref().unwrap();
    assert_eq!(card.state.text, "1 step to run");
    // Its rows say what ran: no log repeats them.
    assert!(
        !page
            .sections
            .iter()
            .any(|s| { matches!(s, PageSection::Lines { label, .. } if label == "Ship log") })
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_branch_moved_since_its_push_keeps_undo_and_logs_its_update() {
    use crate::feature::{BaseUpdate, RepoPlan, ShipDone, UpdateWay};
    let dir = std::env::temp_dir().join(format!("gerdr-ship-moved-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut api = repo("api", true);
    api.worktree = dir.clone();
    let mut f = feature("s", vec![api], Stage::ALL.len());
    f.status = Status::Done;
    f.ship_ran(ShipDone {
        at: 1_900,
        repo: "api".into(),
        step: ShipStep::Push,
        sha: Some("3f9c2a1deadbeef".into()),
        url: None,
        undone: None,
    });
    f.shipping.updates.push(BaseUpdate {
        at: 1_950,
        repo: "api".into(),
        way: UpdateWay::Merge,
        onto: "origin/main".into(),
        onto_sha: "6496d98aaaa".into(),
        before: "3f9c2a1deadbeef".into(),
        after: "73462c1bbbb".into(),
    });
    f.ship_plan
        .repos
        .insert("api".into(), RepoPlan::new(Route::Pr));
    // The branch took its base in: origin has the push from before.
    let mut found = check(&[], &["api"], &[]).unwrap();
    found.repos[0].head = Some("73462c1bbbb".into());
    let p = probe(Some(found));
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    // Read not yet, its card's buttons wait for it: none sits on the
    // title's row meanwhile.
    let unread = page_actions(&f, Stage::Ship, RowCtx::default());
    assert!(
        !unread
            .iter()
            .any(|(_, o)| matches!(o, PanelOutcome::UndoShip(..)))
    );
    let ctx = RowCtx {
        ship_read: true,
        ..RowCtx::default()
    };
    let actions = page_actions(&f, Stage::Ship, ctx);
    let page = stage_page(&f, Stage::Ship, &state, &actions, 2_000);
    let Some(PageSection::ShipGroup(group)) = page.sections.get(3) else {
        panic!("no card: {:?}", page.sections);
    };
    let again = &group.steps[0];
    assert_eq!(
        again.label,
        "Push feature/s to origin again: it moved since"
    );
    assert!(!again.done);
    // Its undo is on its row, not left over for the page's title.
    let undo = again.button.expect("an undo on the row");
    assert_eq!(
        actions[undo].1,
        PanelOutcome::UndoShip("api".into(), ShipStep::Push)
    );
    // The log, with its update from the base, once no card shows.
    assert_eq!(
        ship_log_lines(&f, 2_000),
        vec![
            line(
                "just now \u{b7} api: merged origin/main \u{b7} 6496d98",
                CheckTone::Note
            ),
            line(
                "1m ago \u{b7} api: pushed feature/s \u{b7} 3f9c2a1",
                CheckTone::Note
            ),
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_workspace_shipping_left_open_can_still_close() {
    let mut f = feature("s", vec![repo("api", true)], Stage::ALL.len());
    f.status = Status::Done;
    f.dir = std::env::temp_dir().join(format!("gerdr-close-left-{}", std::process::id()));
    std::fs::create_dir_all(&f.dir).unwrap();
    let close = |f: &Feature| {
        let actions = page_actions(f, Stage::Ship, RowCtx::default());
        let page = stage_page(f, Stage::Ship, &PanelState::default(), &actions, 2_000);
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
    assert_eq!(close(&f), Some(PanelOutcome::CloseShipped));
    // The way out: primary.
    let style = |f: &Feature| {
        let actions = page_actions(f, Stage::Ship, RowCtx::default());
        (actions.iter())
            .find(|(_, o)| *o == PanelOutcome::CloseShipped)
            .map(|(b, _)| b.style)
    };
    assert_eq!(style(&f), Some(ButtonStyle::Primary));
    // Closed once and reopened: it closes again.
    f.after_ran(crate::feature::AfterDone {
        at: 1_950,
        step: crate::feature::AfterStep::Close,
        tabs: Vec::new(),
        heads: Vec::new(),
        undone: Some(1_960),
    });
    assert_eq!(close(&f), Some(PanelOutcome::CloseShipped));
    f.shipping.after.clear();
    std::fs::remove_dir_all(&f.dir).unwrap();
    // Its folder gone: no workspace to close.
    assert_eq!(close(&f), None);
}

#[test]
fn what_followed_shipping_shows_with_its_undo() {
    use crate::feature::{AfterDone, AfterStep, KeptHead, RepoPlan, ShipDone};
    let dir = std::env::temp_dir().join(format!("gerdr-ship-after-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut api = repo("api", true);
    api.worktree = dir.clone();
    let mut f = feature("s", vec![api], Stage::ALL.len());
    f.status = Status::Done;
    f.ship_ran(ShipDone {
        at: 1_900,
        repo: "api".into(),
        step: ShipStep::Push,
        sha: Some("3f9c2a1deadbeef".into()),
        url: None,
        undone: None,
    });
    f.ship_plan
        .repos
        .insert("api".into(), RepoPlan::new(Route::Pr));
    let after = |at, step, heads: Vec<KeptHead>| AfterDone {
        at,
        step,
        tabs: Vec::new(),
        heads,
        undone: None,
    };
    f.after_ran(after(1_950, AfterStep::Close, Vec::new()));
    let mut found = check(&[], &["api"], &[]).unwrap();
    found.repos[0].head = Some("3f9c2a1deadbeef".into());
    let p = probe(Some(found));
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let ctx = RowCtx {
        ship_read: true,
        ..RowCtx::default()
    };
    let afterwards = |f: &Feature, actions: &[(PageButton, PanelOutcome)]| {
        let page = stage_page(f, Stage::Ship, &state, actions, 2_000);
        let group = page.sections.iter().find_map(|s| match s {
            PageSection::ShipGroup(g) if g.head == "Afterwards" => Some(g.clone()),
            _ => None,
        });
        (group.expect("an Afterwards group"), page)
    };
    // Its tabs come back first: the latest that can be undone.
    let actions = page_actions(&f, Stage::Ship, ctx);
    let undos: Vec<&PanelOutcome> = (actions.iter())
        .map(|(_, o)| o)
        .filter(|o| matches!(o, PanelOutcome::UndoShip(..) | PanelOutcome::UndoAfter(_)))
        .collect();
    assert_eq!(
        undos,
        [
            &PanelOutcome::UndoAfter(AfterStep::Close),
            &PanelOutcome::UndoShip("api".into(), ShipStep::Push)
        ]
    );
    let (group, page) = afterwards(&f, &actions);
    assert_eq!(group.steps.len(), 1);
    assert_eq!(group.steps[0].label, "Closed the workspace");
    assert!(group.steps[0].done);
    let button = group.steps[0].button.expect("its undo");
    assert_eq!(actions[button].1, PanelOutcome::UndoAfter(AfterStep::Close));
    assert_eq!(actions[button].0.label, "Undo");
    // A step's undo names it: two never read the same off their rows.
    let push = PanelOutcome::UndoShip("api".into(), ShipStep::Push);
    let named = actions.iter().find(|(_, o)| *o == push).unwrap();
    assert_eq!(named.0.label, "Undo push\u{2026}");
    // Its cards and Afterwards say what ran: the log isn't shown again.
    assert!(
        !page
            .sections
            .iter()
            .any(|s| { matches!(s, PageSection::Lines { label, .. } if label == "Ship log") })
    );
    let log = ship_log_lines(&f, 2_000);
    assert_eq!(log[0].text, "just now \u{b7} closed the workspace");
    // Alt+Z: off the rows, the latest; on api's, its push.
    let alt_z = |repo: Option<&str>| {
        let keys = ship_keys(&f, ctx, Some(&p), repo);
        let key = keys.into_iter().find(|k| k.chord == "Alt+Z").unwrap();
        (key.what, key.outcome)
    };
    // The hint says what its button says.
    assert_eq!(
        alt_z(None),
        ("undo".to_owned(), PanelOutcome::UndoAfter(AfterStep::Close))
    );
    assert_eq!(
        alt_z(Some("api")).1,
        PanelOutcome::UndoShip("api".into(), ShipStep::Push)
    );

    // Its worktrees gone since, they come back first, then its tabs.
    let head = KeptHead {
        repo: "api".into(),
        sha: "3f9c2a1deadbeef".into(),
        changes: None,
    };
    f.after_ran(after(1_990, AfterStep::Remove, vec![head]));
    let why = crate::features::shipping::after::after_refusal(&f, AfterStep::Close).unwrap();
    assert_eq!(
        why,
        "The worktrees of \u{201c}Feature s\u{201d} are gone: restore them first"
    );
    let actions = page_actions(&f, Stage::Ship, ctx);
    assert!(
        actions
            .iter()
            .any(|(_, o)| *o == PanelOutcome::UndoAfter(AfterStep::Remove))
    );
    assert!(
        !actions
            .iter()
            .any(|(_, o)| *o == PanelOutcome::UndoAfter(AfterStep::Close))
    );
    f.after_undid(AfterStep::Remove, 1_995);
    assert!(f.after_done(AfterStep::Remove).is_none());
    let actions = page_actions(&f, Stage::Ship, ctx);
    let (group, _) = afterwards(&f, &actions);
    let labels: Vec<(&str, Option<&str>)> = (group.steps.iter())
        .map(|s| (s.label.as_str(), s.detail.as_ref().map(|d| d.text.as_str())))
        .collect();
    assert_eq!(
        labels,
        [
            ("Closed the workspace", Some("just now")),
            (
                "Removed the worktree and branch",
                Some("just now \u{b7} restored just now")
            ),
        ]
    );
    assert!(group.steps[1].button.is_none());
    assert!(group.steps[0].button.is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ships_buttons_have_keys_that_follow_the_selected_repository() {
    use crate::feature::{Pr, RepoPlan, ShipDone, UpdateWay};
    let root = std::env::temp_dir().join(format!("gerdr-ship-keys-{}", std::process::id()));
    let mut repos = Vec::new();
    for name in ["api", "web"] {
        let mut r = repo(name, true);
        r.worktree = root.join(name);
        std::fs::create_dir_all(&r.worktree).unwrap();
        repos.push(r);
    }
    let mut f = feature("s", repos, Stage::ALL.len());
    f.status = Status::Done;
    for name in ["api", "web"] {
        f.ship_ran(ShipDone {
            at: 1_900,
            repo: name.into(),
            step: ShipStep::Push,
            sha: Some(format!("{name}-head")),
            url: None,
            undone: None,
        });
        f.ship_plan
            .repos
            .insert(name.into(), RepoPlan::new(Route::Pr));
    }
    f.shipping.prs.push(Pr {
        repo: "web".into(),
        url: "https://github.com/o/web/pull/7".into(),
    });
    let mut found = check(&[], &["api", "web"], &[]).unwrap();
    found.repos[0].head = Some("api-head".into());
    found.repos[1].head = Some("web-head".into());
    let mut p = probe(Some(found));
    // api's base conflicts, web's merges cleanly.
    p.bases.insert(
        "api".into(),
        ship::BaseState {
            onto: "origin/main".into(),
            behind: 2,
            conflicts: vec!["a.rs".into()],
            ..ship::BaseState::default()
        },
    );
    p.bases.insert(
        "web".into(),
        ship::BaseState {
            onto: "origin/main".into(),
            behind: 1,
            ..ship::BaseState::default()
        },
    );
    let ctx = RowCtx {
        ship_read: true,
        ..RowCtx::default()
    };
    let of = |repo: Option<&str>| -> Vec<(&'static str, PanelOutcome)> {
        (ship_keys(&f, ctx, Some(&p), repo).into_iter())
            .map(|k| (k.chord, k.outcome))
            .collect()
    };
    // No row: the first card's, api's conflicts.
    assert_eq!(
        of(None),
        [
            (
                "Ctrl+M",
                PanelOutcome::ResolveConflicts("api".into(), false)
            ),
            (
                "Ctrl+Shift+M",
                PanelOutcome::UpdateBase("web".into(), UpdateWay::Rebase)
            ),
            ("Alt+M", PanelOutcome::ResolveConflicts("api".into(), true)),
            // Every repository's: web's clean merge before api's conflicts.
            ("Ctrl+Alt+M", PanelOutcome::UpdateAllBases),
            ("Alt+Shift+M", PanelOutcome::ResolveAllConflicts(true)),
            (
                "Ctrl+Shift+O",
                PanelOutcome::OpenPr("https://github.com/o/web/pull/7".into())
            ),
            // The latest step: web's push ran after api's.
            (
                "Alt+Z",
                PanelOutcome::UndoShip("web".into(), ShipStep::Push)
            ),
            ("Ctrl+R", PanelOutcome::WriteSummary),
            ("Ctrl+E", PanelOutcome::EditSummary),
            ("F5", PanelOutcome::CheckShip),
        ]
    );
    let undo = ship_keys(&f, ctx, Some(&p), None);
    let undo = undo.iter().find(|k| k.chord == "Alt+Z").unwrap();
    // As its button says it, naming the step and its repository.
    assert_eq!(undo.what, "undo push in web\u{2026}");
    // On web's rows: web's merge, its pull request, its push.
    let web = of(Some("web"));
    assert!(web.contains(&(
        "Ctrl+M",
        PanelOutcome::UpdateBase("web".into(), UpdateWay::Merge)
    )));
    assert!(web.contains(&(
        "Alt+Z",
        PanelOutcome::UndoShip("web".into(), ShipStep::Push)
    )));
    let api = of(Some("api"));
    assert!(api.contains(&(
        "Alt+Z",
        PanelOutcome::UndoShip("api".into(), ShipStep::Push)
    )));
    assert!(
        !web.iter().any(|(chord, _)| *chord == "Alt+M"),
        "web has no conflicts"
    );
    // Both conflicting: each card fixes its own, the Ship check all.
    let mut both = p.clone();
    if let Some(web) = both.bases.get_mut("web") {
        web.conflicts = vec!["b.rs".into()];
    }
    let keys = ship_keys(&f, ctx, Some(&both), Some("web"));
    let resolve = keys.iter().find(|k| k.chord == "Ctrl+M").unwrap();
    assert_eq!(
        resolve.outcome,
        PanelOutcome::ResolveConflicts("web".into(), false)
    );
    assert_eq!(resolve.what, "fix");
    let all = keys.iter().find(|k| k.chord == "Ctrl+Alt+M").unwrap();
    assert_eq!(all.outcome, PanelOutcome::ResolveAllConflicts(false));
    assert_eq!(all.what, "resolve all with agent");
    // Every repository's under the Ship check, outlined; each card's own,
    // text only.
    let mut actions = page_actions(&f, Stage::Ship, ctx);
    actions.extend(ship_base_actions(&f, Some(&p)));
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let page = stage_page(&f, Stage::Ship, &state, &actions, 2_000);
    let bar: Vec<Vec<(&str, ButtonStyle)>> = (page.sections.iter())
        .find_map(|s| match s {
            PageSection::Toolbar { groups } => Some(groups),
            _ => None,
        })
        .expect("the Ship check's toolbar")
        .iter()
        .map(|(_, g)| {
            (g.iter())
                .map(|&i| (actions[i].0.label.as_str(), actions[i].0.style))
                .collect()
        })
        .collect();
    assert_eq!(
        bar,
        [
            vec![
                ("Merge main into all\u{2026}", ButtonStyle::Plain),
                ("Resolve all with agent", ButtonStyle::Plain),
                ("Plan resolution of all", ButtonStyle::Plain),
            ],
            vec![("Check again", ButtonStyle::Quiet)],
        ]
    );
    let own: Vec<(&str, ButtonStyle)> = (actions.iter())
        .filter(|(_, o)| {
            matches!(
                o,
                PanelOutcome::ResolveConflicts(..) | PanelOutcome::UpdateBase(..)
            )
        })
        .map(|(b, _)| (b.label.as_str(), b.style))
        .collect();
    assert_eq!(
        own,
        [
            ("Fix", ButtonStyle::Quiet),
            ("Plan", ButtonStyle::Quiet),
            ("Merge main in\u{2026}", ButtonStyle::Quiet),
            ("Rebase\u{2026}", ButtonStyle::Quiet),
        ]
    );
    // Keys come as their own symbol (checklist K8).
    let keys = ship_keys(&f, ctx, Some(&p), None);
    let pressed = |ctrl, shift, alt, sym| {
        let mods = ModifiersState {
            ctrl,
            shift,
            alt,
            ..ModifiersState::default()
        };
        (keys.iter())
            .find(|k| crate::ui::key_table::is(k.chord, &mods, sym))
            .map(|k| k.chord)
    };
    assert_eq!(pressed(true, false, false, Keysym::m), Some("Ctrl+M"));
    assert_eq!(pressed(true, true, false, Keysym::m), Some("Ctrl+Shift+M"));
    assert_eq!(pressed(false, false, true, Keysym::m), Some("Alt+M"));
    assert_eq!(pressed(true, false, true, Keysym::m), Some("Ctrl+Alt+M"));
    assert_eq!(pressed(false, true, true, Keysym::m), Some("Alt+Shift+M"));
    assert_eq!(pressed(false, false, true, Keysym::z), Some("Alt+Z"));
    assert_eq!(pressed(false, false, false, Keysym::m), None);
    assert_eq!(pressed(true, false, false, Keysym::z), None);
    // While an agent resolves: stop it by the key that abandons, and the
    // footer says so in place of starting over.
    f.shipping.resolving = Some(crate::feature::Resolving {
        at: 1,
        repos: vec![crate::feature::Taking {
            repo: "api".into(),
            onto: "origin/main".into(),
            onto_sha: "b".into(),
            before: "a".into(),
            files: vec!["a.rs".into()],
        }],
        agent: "claude".into(),
        pane: None,
        n: 1,
        planning: false,
        nudged: false,
    });
    // Taken on with web too: one Stop, on its agent's card.
    let mut both = f.clone();
    if let Some(r) = both.shipping.resolving.as_mut() {
        let mut web = r.repos[0].clone();
        web.repo = "web".into();
        r.repos.push(web);
    }
    let stops: Vec<PanelOutcome> = (cards::ship_base_actions(&both, Some(&p)).into_iter())
        .map(|(_, o)| o)
        .filter(|o| matches!(o, PanelOutcome::StopResolving(_)))
        .collect();
    assert_eq!(stops, [PanelOutcome::StopResolving("api".into())]);
    // Stopped from any row: the take is the page's.
    for row in [None, Some("api"), Some("web")] {
        let keys = ship_keys(&f, ctx, Some(&p), row);
        assert!(
            keys.iter().any(|k| k.chord == "Ctrl+Shift+Del"
                && matches!(k.outcome, PanelOutcome::StopResolving(_))),
            "{row:?}"
        );
    }
    let panel = FeaturePanel::default();
    let hints = vec![
        ("Ctrl+Shift+Del".to_owned(), "start over\u{2026}".to_owned()),
        ("F1".to_owned(), "keys".to_owned()),
    ];
    let ships = ship_rows(&f, Some(&p));
    let hints = with_ship_hints(hints, &panel, &f, Stage::Ship, (ctx, Some(&p)), &ships);
    let stop = (hints.iter())
        .filter(|(k, _)| k == "Ctrl+Shift+Del")
        .collect::<Vec<_>>();
    assert_eq!(
        stop,
        [&("Ctrl+Shift+Del".to_owned(), "stop\u{2026}".to_owned())]
    );
    assert_eq!(hints.last().unwrap().0, "F1", "before F1");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_blocked_ship_says_what_stops_it() {
    let f = feature("s", vec![repo("api", true)], 8);
    let p = probe(check(&["api has uncommitted changes"], &["api"], &[]));
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let actions = page_actions(&f, Stage::Ship, RowCtx::default());
    assert_eq!(
        labels(&actions),
        [
            ("Ship\u{2026}", PanelOutcome::Ship),
            ("Write summary", PanelOutcome::WriteSummary),
            ("Edit", PanelOutcome::EditSummary),
            ("Check again", PanelOutcome::CheckShip),
        ]
    );
    let page = stage_page(&f, Stage::Ship, &state, &actions, 2_000);
    assert_eq!(
        page.sections[0],
        lines(
            "Ship check",
            vec![
                line("api has uncommitted changes", CheckTone::Failed),
                line(
                    "\u{2713} checks passed \u{b7} review done \u{b7} no conflicts",
                    CheckTone::Ready
                )
            ]
        )
    );
    // Below it, what shipping would do, and what comes after.
    let heads: Vec<&str> = (page.sections.iter())
        .filter_map(|s| match s {
            PageSection::ShipGroup(group) => Some(group.head.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(heads, ["api", "Afterwards"]);
    let card = (page.sections.iter())
        .find_map(|s| match s {
            PageSection::ShipGroup(group) => group.card.clone(),
            _ => None,
        })
        .expect("a card");
    assert_eq!(card.meta, "1 commit \u{b7} into main");
    let node = rail_node(&f, Stage::Ship, &state, 2_000);
    assert_eq!(
        (node.mark, node.line.as_str()),
        (NodeMark::Failed, "blocked")
    );
    let ready = probe(check(&[], &["api"], &[]));
    let state = PanelState {
        probe: Some(&ready),
        ..PanelState::default()
    };
    assert_eq!(
        rail_node(&f, Stage::Ship, &state, 2_000).line,
        "ready to ship"
    );
}

#[test]
fn removing_the_worktrees_says_no_retro_follows() {
    let mut f = feature("s", vec![repo("api", true)], 8);
    f.ship_plan.remove_worktrees = true;
    let mut found = check(&[], &["api"], &[]).unwrap();
    found.repos[0].merged = true;
    let ready = probe(Some(found));
    let remove_note = |retro_offered| {
        let state = PanelState {
            probe: Some(&ready),
            ctx: RowCtx {
                retro_offered,
                ..RowCtx::default()
            },
            ..PanelState::default()
        };
        let page = stage_page(&f, Stage::Ship, &state, &[], 2_000);
        let row = (page.sections.iter())
            .find_map(|s| match s {
                PageSection::ShipGroup(g) if g.head == "Afterwards" => g
                    .steps
                    .iter()
                    .find(|r| r.label.starts_with("Remove"))
                    .cloned(),
                _ => None,
            })
            .expect("a Remove row");
        assert!(row.ticked && !row.off, "ticked, and still a choice");
        row.detail.map(|d| d.text)
    };
    assert_eq!(
        remove_note(true).as_deref(),
        Some(super::ship_page::NO_RETRO)
    );
    assert_eq!(remove_note(false), None);
}

#[test]
fn the_agent_taking_on_conflicts_has_its_own_card_on_ship() {
    let mut f = feature("s", vec![repo("api", true)], 8);
    f.shipping.resolving = Some(crate::feature::Resolving {
        at: 1_000,
        repos: vec![crate::feature::Taking {
            repo: "api".into(),
            onto: "origin/main".into(),
            onto_sha: "b".into(),
            before: "a".into(),
            files: vec!["a.rs".into()],
        }],
        agent: "Claude Code".into(),
        pane: Some("p1".into()),
        n: 1,
        planning: true,
        nudged: false,
    });
    let card_of = |p: &Probe, status| {
        let mut actions = page_actions(&f, Stage::Ship, RowCtx::default());
        actions.extend(ship_base_actions(&f, Some(p)));
        let state = PanelState {
            probe: Some(p),
            resolving_status: status,
            ..PanelState::default()
        };
        let page = stage_page(&f, Stage::Ship, &state, &actions, 1_120);
        let card = (page.sections.iter()).find_map(|s| match s {
            PageSection::Agent {
                name,
                status,
                waits,
                buttons,
                ..
            } if name == "Claude Code" => {
                let said: Vec<&str> = (buttons.iter())
                    .map(|&i| actions[i].0.label.as_str())
                    .collect();
                Some((status.clone(), *waits, said.join(" | ")))
            }
            _ => None,
        });
        // The repositories' cards hold none of its buttons: they are its.
        let on_repos: Vec<&str> = (page.sections.iter())
            .filter_map(|s| match s {
                PageSection::ShipGroup(g) => g.card.as_ref(),
                _ => None,
            })
            .flat_map(|c| c.buttons.iter().map(|&i| actions[i].0.label.as_str()))
            .collect();
        let its = [
            "Show agent",
            "Review plan",
            "Resolve as planned",
            "Stop\u{2026}",
        ];
        assert!(!on_repos.iter().any(|l| its.contains(l)), "{on_repos:?}");
        let groups = (page.sections.iter())
            .filter(|s| matches!(s, PageSection::ShipGroup(g) if g.card.is_some()))
            .count();
        assert!(groups > 0, "the repository's card shows meanwhile");
        card.expect("the agent's card")
    };
    let p = probe(check(&[], &["api"], &[]));
    let (status, waits, buttons) = card_of(&p, (Some(AgentStatus::Working), true));
    assert!(
        status.starts_with("plans the conflicts in api \u{b7} working \u{b7} started"),
        "{status}"
    );
    assert!(!waits);
    assert_eq!(buttons, "Show agent | Stop\u{2026}");
    // Its plan written: the user's turn, to review it or resolve as planned.
    let mut planned = p.clone();
    planned.resolution = Some(ship::Resolution {
        at: 1_000,
        planning: true,
        plan: true,
        ..ship::Resolution::default()
    });
    let (status, waits, buttons) = card_of(&planned, (Some(AgentStatus::Idle), true));
    assert!(status.contains("plan written: review it"), "{status}");
    assert!(waits);
    assert_eq!(
        buttons,
        "Show agent | Review plan | Resolve as planned | Stop\u{2026}"
    );
    // Its tab closed: it says so.
    let (status, ..) = card_of(&p, (None, false));
    assert!(status.contains("tab closed"), "{status}");
}

#[test]
fn a_cards_line_says_the_stage_and_how_it_stands_else_how_long_it_sat() {
    let state = LineState::from(&PanelState::default());
    let now = 10 * 86_400;
    let mut f = feature("d", vec![repo("api", true)], 2);
    f.created = 0;
    f.history = vec![feature::Event {
        at: now - 3 * 86_400,
        what: "Plan ticked".into(),
    }];
    assert_eq!(
        card_line(&f, Some(Stage::Build), &state, now),
        format!(
            "Build \u{b7} {}",
            crate::sys::clock::ago(now, now - 3 * 86_400)
        ),
    );
    let setting_up = LineState {
        setup: Some("npm ci"),
        ..LineState::from(&PanelState::default())
    };
    assert_eq!(
        card_line(&f, Some(Stage::Build), &setting_up, now),
        "Build \u{b7} setting up",
    );
    assert_eq!(card_line(&f, None, &state, now), "Every stage done");
}

#[test]
fn a_card_says_what_the_rail_says_of_work_sent_back_to_build() {
    use chrome::CardTone::{Waits, Working};
    let state = LineState::from(&PanelState::default());
    let mut f = feature("d", vec![repo("api", true)], 5);
    f.verify = Some(feature::verify::VerifyRun {
        passed: Some(false),
        ..Default::default()
    });
    let status = |back| card_status(&f, &state, CardHold::default(), back, 0);
    let runs = status(Some(Rework::Runs(Dot::Working)));
    assert_eq!(runs.0, Some(Stage::Build));
    assert_eq!(runs.1, "Build \u{b7} working again");
    assert_eq!(runs.2, Working);
    let waits = status(Some(Rework::Waits));
    assert_eq!(waits.1, "Build \u{b7} waiting to send");
    assert_eq!(waits.2, Waits);
    assert_eq!(status(None).0, f.current());
}

#[test]
fn a_fix_round_sent_back_to_build_by_its_commits_reads_the_same_everywhere() {
    let state = LineState::from(&PanelState::default());
    let verify = feature("d", vec![repo("api", true)], stage_index(Stage::Verify));
    let mut f = in_round(verify, Stage::Verify, FixPhase::Fixing);
    let status = |f: &Feature| card_status(f, &state, CardHold::default(), None, 0).1;
    assert_eq!(status(&f), "Verify \u{b7} making fixes");
    // Its first commit has Build to do again: the rail's node is Build's.
    f.untick(Stage::Build, 5);
    assert_eq!(f.current(), Some(Stage::Build));
    assert_eq!(status(&f), "Build \u{b7} making fixes");
    // Its agent resting is the round's to end, not a Build stopped short.
    let run = feature::agents::StageRun {
        pane: Some("p".into()),
        started: 1,
        ..Default::default()
    };
    let idle = Some(AgentStatus::Idle);
    let read = crate::features::stages::agents::as_read(&f, Stage::Build, &run);
    assert_eq!(
        crate::features::stages::agents::agent_standing(&read, Stage::Build, idle, 9),
        chrome::Standing::Done
    );
    let waits = crate::features::stages::agents::waits_on_you(&read, Stage::Build, idle);
    assert!(!waits);
}

#[test]
fn an_agent_gone_from_its_tab_reads_failed_on_the_rail_and_the_card() {
    let mut f = feature("d", vec![repo("api", true)], stage_index(Stage::Plan));
    let run = feature::agents::StageRun {
        pane: Some("p".into()),
        ..Default::default()
    };
    f.runs.insert(Stage::Plan, run);
    let state = LineState {
        agent: Some(chrome::Standing::Failed),
        ..LineState::from(&PanelState::default())
    };
    assert_eq!(current_line(&f, Stage::Plan, &state, 0), "failed");
    let tone = card_tone(&f, Some(Stage::Plan), &state, CardHold::default());
    assert_eq!(tone, chrome::CardTone::Failed);
    let ctx = RowCtx::default();
    assert_eq!(node_mark(&f, Stage::Plan, ctx, &state), NodeMark::Failed);
}

#[test]
fn an_approval_logs_one_line_and_its_toast_says_it_and_what_is_next() {
    let mut f = feature("d", vec![repo("api", true)], 1);
    assert_eq!(f.current(), Some(Stage::Plan));
    let before = f.history.len();
    f.tick(5, "you", None);
    assert_eq!(f.history.len(), before + 1);
    assert_eq!(
        done_toast(&f, Stage::Plan),
        "Plan approved \u{b7} Plan review is next"
    );
    f.tick_said(
        6,
        "gerdr",
        None,
        "done: every milestone ticked and committed",
    );
    assert_eq!(
        done_toast(&f, Stage::PlanReview),
        "Plan review done: every milestone ticked and committed \u{b7} Build is next"
    );
}

#[test]
fn a_cards_tone_puts_a_failure_over_a_gate_over_work() {
    use chrome::CardTone::{Failed, Idle, Waits, Working};
    let state = LineState::from(&PanelState::default());
    let f = feature("d", vec![repo("api", true)], 2);
    let tone = |gate, busy| card_tone(&f, Some(Stage::Build), &state, CardHold { gate, busy });
    assert_eq!(tone(false, false), Idle);
    assert_eq!(tone(false, true), Working);
    assert_eq!(tone(true, true), Waits);
    let mut verify = feature("d", vec![repo("api", true)], 3);
    verify.verify = Some(feature::verify::VerifyRun {
        passed: Some(false),
        ..Default::default()
    });
    let hold = CardHold {
        gate: true,
        busy: true,
    };
    assert_eq!(
        card_tone(&verify, Some(Stage::Verify), &state, hold),
        Failed
    );
}

#[test]
fn a_done_stage_says_when_and_reopens_and_a_later_one_waits() {
    let mut f = feature("d", vec![repo("api", true)], 2);
    f.marks.get_mut(&Stage::Plan).unwrap().note = "looks good".into();
    let mut built = feature("d", vec![repo("api", true)], 4);
    built.marks.get_mut(&Stage::Plan).unwrap().note = "looks good".into();
    let state = PanelState::default();
    let actions = page_actions(&f, Stage::Plan, RowCtx::default());
    assert_eq!(
        labels(&actions),
        [
            ("Go to Plan review", PanelOutcome::GoToCurrent),
            ("Reopen", PanelOutcome::Untick(Stage::Plan)),
        ]
    );
    assert_eq!(actions[0].0.style, ButtonStyle::Primary);
    assert_eq!(actions[1].0.style, ButtonStyle::Plain);
    let page = stage_page(&f, Stage::Plan, &state, &actions, 2_060);
    assert_eq!(
        page.status,
        Some(line("Done 1m ago by you", CheckTone::Ready))
    );
    assert_eq!(
        page.sections[0],
        lines("Note", vec![line("looks good", CheckTone::Note)])
    );
    // Code changed since Build was marked: stale, Discover not.
    let f = built;
    let p = probe(None);
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let node = rail_node(&f, Stage::Build, &state, 2_060);
    assert_eq!(
        (node.mark, node.line.as_str()),
        (NodeMark::Stale, "code changed")
    );
    assert_eq!(
        rail_node(&f, Stage::Discover, &state, 2_060).mark,
        NodeMark::Done
    );
    let page = stage_page(&f, Stage::Build, &state, &[], 2_060);
    assert!(page.sections.contains(&lines(
        "Stale",
        vec![line(
            "The code changed since it was marked",
            CheckTone::Blocker
        )]
    )));
    // A later stage: what it is for, what comes first, no buttons.
    assert!(page_actions(&f, Stage::Ship, RowCtx::default()).is_empty());
    let page = stage_page(&f, Stage::Ship, &state, &[], 2_060);
    assert_eq!(page.about, Stage::Ship.about());
    assert_eq!(
        page.status,
        Some(line("Comes after Manual test", CheckTone::Note))
    );
    assert!(page.sections.is_empty() && page.buttons.is_empty());
    assert_eq!(
        page_enter(&f, Stage::Ship, RowCtx::default()),
        Some(PanelOutcome::NotYet(Stage::Verify))
    );
}

#[test]
fn a_tick_said_with_its_reason_shows_once() {
    let mut f = feature("a", vec![repo("api", true)], 0);
    for (at, what) in [
        (1_000, "Plan approved"),
        (1_000, "Plan ticked"),
        (1_200, "Code review ticked"),
        (1_300, "Verify run 2 passed"),
        (1_301, "Verify ticked"),
    ] {
        f.history.push(Event {
            at,
            what: what.into(),
        });
    }
    let rows: Vec<String> = activity(&f, 1_400).into_iter().map(|r| r.what).collect();
    assert_eq!(
        rows,
        ["Verify run 2 passed", "Code review ticked", "Plan approved"]
    );
}

#[test]
fn the_same_activity_line_in_a_row_shows_once_with_how_many_times() {
    let mut f = feature("a", vec![repo("api", true)], 0);
    for (at, what) in [
        (1_000, "workspace reopened"),
        (1_100, "Ship approved"),
        (1_200, "workspace reopened"),
        (1_300, "workspace reopened"),
        (1_400, "workspace reopened"),
    ] {
        f.history.push(Event {
            at,
            what: what.into(),
        });
    }
    let rows = activity(&f, 1_460);
    let got: Vec<(&str, &str)> = (rows.iter())
        .map(|r| (r.what.as_str(), r.ago.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("Workspace reopened \u{b7} 3 times", "1m ago"),
            ("Ship approved", "6m ago"),
            ("Workspace reopened", "7m ago"),
        ]
    );
}

#[test]
fn the_activity_is_newest_first_in_its_tones() {
    let mut f = feature("a", vec![repo("api", true)], 0);
    for (at, what) in [
        (1_000, "Brief ticked"),
        (1_100, "Plan sent back (1)"),
        (1_200, "Verify run 1 failed: api: npm test"),
        (1_300, "touched web"),
        (1_400, "Set up"),
        (1_500, "Code changed: Build to do again"),
        (1_600, "Verify run 2 passed"),
    ] {
        f.history.push(Event {
            at,
            what: what.into(),
        });
    }
    let rows = activity(&f, 1_660);
    let got: Vec<(&str, &str, CheckTone)> = (rows.iter())
        .map(|r| (r.what.as_str(), r.ago.as_str(), r.tone))
        .collect();
    assert_eq!(
        got,
        [
            ("Verify run 2 passed", "1m ago", CheckTone::Ready),
            (
                "Code changed: Build to do again",
                "2m ago",
                CheckTone::Blocker
            ),
            ("Set up", "4m ago", CheckTone::Ready),
            ("Touched web", "6m ago", CheckTone::Note),
            (
                "Verify run 1 failed: api: npm test",
                "7m ago",
                CheckTone::Failed
            ),
            ("Plan sent back (1)", "9m ago", CheckTone::Blocker),
            ("Brief ticked", "11m ago", CheckTone::Ready),
        ]
    );
    assert_eq!(event_tone("Setup started"), CheckTone::Note);
}

#[test]
fn every_gate_decision_reads_in_its_tone() {
    for (what, tone) in [
        ("Plan agent started: Claude Code (run 1)", CheckTone::Note),
        ("Plan ready for review", CheckTone::Note),
        ("Plan approved", CheckTone::Ready),
        ("Brief sent back (2)", CheckTone::Blocker),
        ("Verify run 3 passed", CheckTone::Ready),
        ("Verify run 3 failed: api: npm test", CheckTone::Failed),
        (
            "Verify's failures sent to the Build agent (fix 1 of 3)",
            CheckTone::Note,
        ),
        ("Sent 2 findings to the Build agent", CheckTone::Note),
        (
            "Opened 1 pull request for \u{201c}T\u{201d}",
            CheckTone::Ready,
        ),
        ("Build stopped after milestone 1 of 3", CheckTone::Note),
        ("Shipping stopped: no gh", CheckTone::Blocker),
        // Older records say it so.
        (
            "Plan refused: the agent changed the code in api",
            CheckTone::Failed,
        ),
        (
            "Plan not taken: the agent changed the code in api",
            CheckTone::Blocker,
        ),
        (
            "Build agent couldn't start: no coding agent CLI installed",
            CheckTone::Failed,
        ),
    ] {
        assert_eq!(event_tone(what), tone, "{what}");
    }
}

#[test]
fn a_finished_features_tab_shows_no_code_error_nor_stale_marks() {
    let mut f = feature("d", vec![repo("api", true)], 9);
    f.status = Status::Done;
    let p = Probe {
        stats: BTreeMap::from([("api".to_owned(), feature::page::Stat::default())]),
        ..ship::probe_finished(&f)
    };
    assert!(p.reading.is_err());
    assert_eq!(stale_from(&f, Some(&p)), None);
    let mut q = probe(None);
    q.reading = Ok(feature::patch::Reading {
        patch: "changed".into(),
        ..Default::default()
    });
    assert_eq!(stale_from(&f, Some(&q)), None, "its marks stay as shipped");
    f.status = Status::Open;
    assert!(stale_from(&f, Some(&q)).is_some(), "an open one's go stale");
}

#[test]
fn a_written_plan_offers_review() {
    let mut f = feature("b", vec![repo("api", true)], 1);
    f.runs.insert(Stage::Plan, agent_run(None, None));
    // Not there yet: no button.
    let none = page_actions(&f, Stage::Plan, RowCtx::default());
    assert!(
        !none
            .iter()
            .any(|(_, o)| *o == PanelOutcome::OpenDoc(Stage::Plan))
    );
    let written = RowCtx {
        written: [true; Stage::ALL.len()],
        ..RowCtx::default()
    };
    let actions = page_actions(&f, Stage::Plan, written);
    let got = labels(&actions);
    assert!(got.contains(&("Review", PanelOutcome::OpenDoc(Stage::Plan))));
    assert!(!got.iter().any(|(label, _)| *label == "Preview"));
    // Ready for review: the primary reviews, no second Review.
    f.runs.get_mut(&Stage::Plan).unwrap().phase = crate::feature::run::Phase::Gate { at: 1_500 };
    let actions = page_actions(&f, Stage::Plan, written);
    let reviews = (actions.iter())
        .filter(|(_, o)| *o == PanelOutcome::OpenDoc(Stage::Plan))
        .count();
    assert_eq!(reviews, 1);
    // The primary Review goes to the page's bar, Approve stays on the card.
    let held = actions
        .iter()
        .position(|(_, o)| *o == PanelOutcome::OpenDoc(Stage::Plan))
        .unwrap();
    assert_eq!(actions[held].0.style, ButtonStyle::Primary);
    let approve = actions
        .iter()
        .position(|(_, o)| *o == PanelOutcome::ApproveDoc(Stage::Plan))
        .unwrap();
    let page = stage_page(&f, Stage::Plan, &PanelState::default(), &actions, 2_000);
    let card = page
        .sections
        .iter()
        .find(|s| matches!(s, PageSection::File { .. }));
    assert_eq!(
        card,
        Some(&file(
            "plan.md",
            line("ready for review", CheckTone::Blocker),
            &[approve]
        ))
    );
    assert_eq!(page.primary, Some(held));
}

/// A file reads on its stage's page, under all else, once there is one
/// to read; a stage not reached shows none of it.
#[test]
fn a_stage_page_reads_its_file_last() {
    use crate::text::markdown::DocBlock;
    use std::sync::Arc;
    let blocks = Arc::new(vec![DocBlock::Para("why".into())]);
    let mut p = probe(None);
    p.docs.previews.insert(Stage::Plan, blocks.clone());
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let doc = PageSection::Doc {
        name: "plan.md".to_owned(),
        blocks,
        here: false,
    };
    let has_doc =
        |page: &StagePage| (page.sections.iter()).any(|s| matches!(s, PageSection::Doc { .. }));
    // Not reached yet.
    let later = feature("b", vec![repo("api", true)], 0);
    assert!(!has_doc(&stage_page(
        &later,
        Stage::Plan,
        &state,
        &[],
        2_000
    )));
    // The stage it is at, and one it is past.
    for at in [1, 2] {
        let mut f = feature("b", vec![repo("api", true)], at);
        f.runs.insert(Stage::Plan, agent_run(None, None));
        let page = stage_page(&f, Stage::Plan, &state, &[], 2_000);
        assert_eq!(page.sections.last(), Some(&doc), "at stage {at}");
    }
    // Nothing read: nothing to show.
    let mut f = feature("b", vec![repo("api", true)], 1);
    f.runs.insert(Stage::Plan, agent_run(None, None));
    let none = stage_page(&f, Stage::Plan, &PanelState::default(), &[], 2_000);
    assert!(!has_doc(&none));
    // A stage with no file of its own reads none, whatever was read.
    let mut p = probe(None);
    let read = Arc::new(vec![DocBlock::Para("why".into())]);
    p.docs.previews.insert(Stage::Build, read);
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let f = feature("b", vec![repo("api", true)], 3);
    assert!(!has_doc(&stage_page(&f, Stage::Build, &state, &[], 2_000)));
}

/// A brief ready for review: its page's one review is "Review",
/// and nothing offers a preview of what the page shows.
#[test]
fn a_ready_brief_has_one_review_and_no_preview() {
    let mut f = feature("b", vec![repo("api", true)], 0);
    f.runs.insert(Stage::Discover, agent_run(None, None));
    f.runs.get_mut(&Stage::Discover).unwrap().phase =
        crate::feature::run::Phase::Gate { at: 1_500 };
    let written = RowCtx {
        written: [true; Stage::ALL.len()],
        ..RowCtx::default()
    };
    let actions = page_actions(&f, Stage::Discover, written);
    let got = labels(&actions);
    assert!(got.iter().any(|(label, _)| *label == "Review"));
    assert!(!got.iter().any(|(label, _)| label.contains("Preview")));
    let reviews = (actions.iter())
        .filter(|(_, o)| *o == PanelOutcome::OpenDoc(Stage::Discover))
        .count();
    assert_eq!(reviews, 1);
}

#[test]
fn the_build_page_shows_its_log_by_name_and_its_agent_tail() {
    let mut f = feature("b", vec![repo("api", true)], 3);
    f.runs.insert(Stage::Build, agent_run(Some("p1"), None));
    f.runs.get_mut(&Stage::Build).unwrap().phase =
        crate::feature::run::Phase::Milestone(feature::agents::Stop {
            done: 1,
            total: 3,
            at: 1_900,
        });
    let mut p = probe(None);
    let items = vec![
        (true, "API".to_owned()),
        (true, "UI".to_owned()),
        (false, "Docs".to_owned()),
    ];
    p.docs.milestones.insert(Stage::Build, items.clone());
    let tail = vec!["Editing src/a.rs".to_owned(), "Running tests".to_owned()];
    let state = PanelState {
        probe: Some(&p),
        tail: &tail,
        ..PanelState::default()
    };
    let actions = page_actions(&f, Stage::Build, RowCtx::default());
    let page = stage_page(&f, Stage::Build, &state, &actions, 2_000);
    // The log read beats the counts of the last stop.
    assert_eq!(
        (page.sections.iter()).find(|s| matches!(s, PageSection::Milestones { .. })),
        Some(&PageSection::Milestones {
            label: "Build".to_owned(),
            state: None,
            done: 2,
            total: 3,
            items,
            running: Vec::new(),
            buttons: Vec::new(),
        })
    );
    let PageSection::Agent { tail: shown, .. } = &page.sections[0] else {
        panic!("the agent's card first");
    };
    // Its last lines, all of them while it waits on the user.
    assert!(!shown.is_empty() && tail.ends_with(shown), "{shown:?}");
    // Another stage's card has no tail: it is the current agent's.
    let plan = stage_page(&f, Stage::Plan, &state, &[], 2_000);
    assert!(!plan.sections.iter().any(|s| matches!(
        s,
        PageSection::Agent { tail, .. } if !tail.is_empty()
    )));
    // Each fix round's list comes above, newest first, under its own label.
    let round = |n, items: &[(bool, &str)]| {
        (
            n,
            items.iter().map(|(d, t)| (*d, (*t).to_owned())).collect(),
        )
    };
    let mut read = p.clone();
    read.docs.fix_rounds = vec![
        round(1, &[(true, "r1-1"), (true, "r1-2")]),
        round(3, &[(false, "r3-1")]),
    ];
    // Verify's failures started this one.
    f.verify_fixes = vec![verify_fix(3, 2)];
    let state = PanelState {
        probe: Some(&read),
        ..PanelState::default()
    };
    let page = stage_page(&f, Stage::Build, &state, &actions, 2_000);
    let groups: Vec<(&str, usize, usize)> = (page.sections.iter())
        .filter_map(|section| match section {
            PageSection::Milestones {
                label, done, total, ..
            } => Some((label.as_str(), *done, *total)),
            PageSection::Round(card) => Some((
                card.label.as_str(),
                card.fixes.iter().filter(|(d, _)| *d).count(),
                card.fixes.len(),
            )),
            _ => None,
        })
        .collect();
    // A round known only by the build log has its card all the same.
    assert_eq!(
        groups,
        [
            ("Fix round 3", 0, 1),
            ("Fix round 1", 2, 2),
            ("Build", 2, 3)
        ]
    );
}

#[test]
fn what_blinks_on_builds_page_is_what_the_agent_is_at_work_on() {
    let items: Vec<(bool, String)> = [(true, "a"), (false, "b"), (false, "c"), (false, "d")]
        .map(|(d, t)| (d, t.to_owned()))
        .into();
    // Resting, it is on nothing, whatever the log says.
    assert!(items_running(&items, &[2], false).is_empty());
    // By its marks, several at once.
    assert_eq!(items_running(&items, &[1, 3], true), [1, 3]);
    // An agent that doesn't mark: the first it hasn't done.
    assert_eq!(items_running(&items, &[], true), [1]);
    assert!(items_running(&items[..1], &[], true).is_empty());
}

#[test]
fn a_done_stage_on_the_rail_says_what_ran_it() {
    let run = |agent: &str, model: Option<&str>| feature::agents::StageRun {
        agent: agent.to_owned(),
        model: model.map(str::to_owned),
        ..feature::agents::StageRun::default()
    };
    let mut f = feature("b", vec![repo("api", true)], 2);
    let state = PanelState::default();
    let agent_of = |f: &Feature, stage| rail_node(f, stage, &state, 2_000).agent;
    // Done with no agent, as by hand: nothing to say.
    assert_eq!(agent_of(&f, Stage::Discover), None);
    // Its model, without the word its logo says; else the agent's name.
    f.runs
        .insert(Stage::Discover, run("Claude Code", Some("claude-opus-5-5")));
    f.runs.insert(Stage::Plan, run("Codex", None));
    assert_eq!(
        agent_of(&f, Stage::Discover),
        Some((AgentIcon::Claude, "opus-5-5".to_owned()))
    );
    assert_eq!(
        agent_of(&f, Stage::Plan),
        Some((AgentIcon::Codex, "Codex".to_owned()))
    );
    // Not done yet: it is on the page, and its line says how it goes.
    f.runs.insert(Stage::Build, run("Cursor", Some("grok-4.7")));
    assert_eq!(agent_of(&f, Stage::Build), None);
}

#[test]
fn an_agent_card_of_a_stage_gone_by_names_its_model() {
    let mut f = feature("b", vec![repo("api", true)], 1);
    let run = feature::agents::StageRun {
        agent: "Cursor".to_owned(),
        model: Some("grok-4.7".to_owned()),
        started: 1_000,
        ..feature::agents::StageRun::default()
    };
    f.runs.insert(Stage::Discover, run.clone());
    f.runs.insert(Stage::Plan, run);
    let state = PanelState {
        agent: Some("Cursor working".into()),
        ..PanelState::default()
    };
    let status_of = |stage| match agent_card(&f, stage, &state, &[], 2_000) {
        Some(PageSection::Agent { status, .. }) => status,
        other => panic!("no card: {other:?}"),
    };
    assert!(
        status_of(Stage::Discover).starts_with("grok-4.7 \u{b7} started "),
        "{}",
        status_of(Stage::Discover)
    );
    // The current stage's says what it does, as its status line does.
    assert_eq!(status_of(Stage::Plan), "working");
}

#[test]
fn a_repository_row_shows_its_line_stat_once_read() {
    let f = feature("b", vec![repo("api", true), repo("web", true)], 3);
    let panel = FeaturePanel {
        project: "acme".into(),
        slug: "b".into(),
        ..FeaturePanel::default()
    };
    let slugs = vec!["b".to_owned()];
    let mut p = probe(None);
    let stat = feature::page::Stat {
        files: 2,
        added: 12,
        removed: 3,
    };
    p.stats.insert(f.repos[0].key(), stat);
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let view = tab_view(&panel, &f, &slugs, &state, 2_060);
    let stats: Vec<_> = view.repos.iter().map(|r| r.stat).collect();
    // The one not read shows none, not a zero.
    assert_eq!(stats, [Some(stat), None]);
}

#[test]
fn ctrl_shift_b_flips_the_milestone_choice_on_builds_page_only() {
    let mut f = feature("b", vec![repo("api", true)], 3);
    let mods = ModifiersState {
        ctrl: true,
        shift: true,
        ..ModifiersState::default()
    };
    let ctx = RowCtx::default();
    let mut panel = FeaturePanel {
        slug: "b".into(),
        ..FeaturePanel::default()
    };
    let press =
        |p: &mut FeaturePanel, f: &Feature| p.key(&mods, Keysym::B, f, &[], ctx, &[], &[], &[]);
    assert_eq!(
        press(&mut panel, &f),
        Some(PanelOutcome::FreshMilestones(true))
    );
    f.fresh_milestones = true;
    assert_eq!(
        press(&mut panel, &f),
        Some(PanelOutcome::FreshMilestones(false))
    );
    panel.pick(&f, Stage::Plan);
    assert_eq!(press(&mut panel, &f), None);
}

#[test]
fn only_an_open_build_offers_the_milestone_choice() {
    let mut f = feature("b", vec![repo("api", true)], 3);
    assert!(milestone_switch(&f, Stage::Build));
    assert!(!milestone_switch(&f, Stage::Plan));
    let state = PanelState::default();
    let mode = |f: &Feature| {
        let page = stage_page(f, Stage::Build, &state, &[], 2_000);
        page.sections.into_iter().find_map(|s| match s {
            PageSection::AgentChoice {
                of: chrome::ChoiceOf::Milestones,
                fresh,
            } => Some(fresh),
            _ => None,
        })
    };
    assert_eq!(mode(&f), Some(false));
    f.fresh_milestones = true;
    assert_eq!(mode(&f), Some(true));
    f.status = Status::Abandoned;
    assert!(!milestone_switch(&f, Stage::Build));
    assert_eq!(mode(&f), None);
}

#[test]
fn a_blocked_build_says_why_on_its_page_and_rail() {
    let mut f = feature("b", vec![repo("api", true)], 3);
    let mut run = agent_run(Some("p1"), None);
    run.phase = crate::feature::run::Phase::Blocked(feature::agents::Blocked {
        why: "the plan names no such table".into(),
        at: 1_000,
    });
    f.runs.insert(Stage::Build, run);
    let state = PanelState::default();
    let page = stage_page(&f, Stage::Build, &state, &[], 2_000);
    assert_eq!(
        page.sections.first(),
        Some(&lines(
            "Blocked",
            vec![line("the plan names no such table", CheckTone::Failed)]
        ))
    );
    let node = rail_node(&f, Stage::Build, &state, 2_000);
    assert_eq!(
        (node.mark, node.line.as_str()),
        (NodeMark::Failed, "blocked")
    );
}

#[test]
fn an_open_agents_card_says_how_full_its_context_is() {
    use crate::ai_work::context::Context;
    let mut f = feature("b", vec![repo("api", true)], 5);
    f.runs.insert(Stage::Build, agent_run(Some("p1"), None));
    let n = f.runs[&Stage::Build].n;
    let probe = |n: u32, used: u64| Probe {
        contexts: [(
            Stage::Build,
            (
                n,
                Context {
                    used,
                    window: Some(1_000_000),
                },
            ),
        )]
        .into(),
        ..ship::probe_seen(&f)
    };
    let status = |f: &Feature, probe: &Probe| {
        let state = PanelState {
            probe: Some(probe),
            fix_picks: vec![AgentChip {
                icon: AgentIcon::from_agent("Claude Code"),
                name: "Claude Code".into(),
                lit: true,
                off: false,
            }],
            ..PanelState::default()
        };
        let actions = page_actions(f, Stage::AiReview, RowCtx::default());
        let page = stage_page(f, Stage::AiReview, &state, &actions, 2_000);
        page.sections.iter().find_map(|s| match s {
            PageSection::Agent {
                stage: Stage::Build,
                status,
                ..
            } => Some(status.clone()),
            _ => None,
        })
    };
    let said = |what: &str| Some(format!("Build agent \u{b7} next fixes: this agent{what}"));
    assert_eq!(
        status(&f, &probe(n, 84_002)),
        said(" \u{b7} context 84k / 1M")
    );
    assert_eq!(
        status(&f, &probe(n, 850_000)),
        said(" \u{b7} context 850k / 1M, nearly full")
    );
    // Read of another run: not this agent's.
    assert_eq!(status(&f, &probe(n + 1, 84_002)), said(""));
    // Fresh agents picked: the fixes don't go to this chat.
    let big = probe(n, 850_000);
    let mut f = f.clone();
    f.fresh_fixes = true;
    assert_eq!(
        status(&f, &big),
        Some("Build agent \u{b7} next fixes: a fresh Claude Code".into())
    );
}

#[test]
fn the_fix_agent_choice_says_when_its_context_suggests_the_other() {
    use crate::ai_work::context::Context;
    let mut f = feature("b", vec![repo("api", true)], 5);
    f.runs.insert(Stage::Build, agent_run(Some("p1"), None));
    let n = f.runs[&Stage::Build].n;
    let seen = ship::probe_seen(&f);
    let probe = |used: u64| Probe {
        contexts: [(
            Stage::Build,
            (
                n,
                Context {
                    used,
                    window: Some(1_000_000),
                },
            ),
        )]
        .into(),
        ..seen.clone()
    };
    // The line right under the switch, if any.
    let note = |f: &Feature, probe: &Probe| {
        let state = PanelState {
            probe: Some(probe),
            fix_picks: vec![AgentChip {
                icon: AgentIcon::from_agent("Claude Code"),
                name: "Claude Code".into(),
                lit: true,
                off: false,
            }],
            ..PanelState::default()
        };
        let actions = page_actions(f, Stage::AiReview, RowCtx::default());
        let page = stage_page(f, Stage::AiReview, &state, &actions, 2_000);
        let at = (page.sections.iter()).position(|s| {
            matches!(
                s,
                PageSection::AgentChoice {
                    of: chrome::ChoiceOf::Fixes,
                    ..
                }
            )
        })?;
        match page.sections.get(at + 1)? {
            PageSection::Lines { label, lines } if label.is_empty() => Some(lines.clone()),
            _ => None,
        }
    };
    // Kept, past 150k: a warning.
    assert_eq!(
        note(&f, &probe(160_000)),
        Some(vec![line(
            "context 160k / 1M: a fresh agent may fix better",
            CheckTone::Blocker
        )])
    );
    assert_eq!(note(&f, &probe(100_000)), None);
    // A fresh one picked, the open one under 50k: a note.
    f.fresh_fixes = true;
    assert_eq!(
        note(&f, &probe(30_000)),
        Some(vec![line(
            "context 30k / 1M: the open agent could take these fixes",
            CheckTone::Note
        )])
    );
    assert_eq!(note(&f, &probe(160_000)), None);
}

#[test]
fn fix_pages_choose_the_open_build_agent_or_a_fresh_one() {
    let chip = AgentChip {
        icon: AgentIcon::from_agent("Claude Code"),
        name: "Claude Code".into(),
        lit: true,
        off: false,
    };
    let state = PanelState {
        fix_picks: vec![chip],
        ..PanelState::default()
    };
    // AI review, Build's agent still open: the fixes go to it.
    let mut f = feature("b", vec![repo("api", true)], 5);
    f.runs.insert(Stage::Build, agent_run(Some("p1"), None));
    let seen = |f: &Feature| {
        let actions = page_actions(f, Stage::AiReview, RowCtx::default());
        let page = stage_page(f, Stage::AiReview, &state, &actions, 2_000);
        let status = page.sections.iter().find_map(|s| match s {
            PageSection::Agent {
                stage: Stage::Build,
                status,
                ..
            } => Some(status.clone()),
            _ => None,
        });
        let mode = page.sections.iter().find_map(|s| match s {
            PageSection::AgentChoice {
                of: chrome::ChoiceOf::Fixes,
                fresh,
            } => Some(*fresh),
            _ => None,
        });
        (status, mode)
    };
    assert_eq!(
        seen(&f),
        (
            Some("Build agent \u{b7} next fixes: this agent".into()),
            Some(false)
        )
    );
    // Its card shows that agent's tab, as Build's page does.
    let actions = page_actions(&f, Stage::AiReview, panes_there(&f, RowCtx::default()));
    let page = stage_page(&f, Stage::AiReview, &state, &actions, 2_000);
    let held: Vec<&PanelOutcome> = (page.sections.iter())
        .find_map(|s| match s {
            PageSection::Agent {
                stage: Stage::Build,
                buttons,
                ..
            } => Some(buttons.iter().map(|&i| &actions[i].1).collect()),
            _ => None,
        })
        .unwrap_or_default();
    assert_eq!(held, [&PanelOutcome::ShowAgent(Stage::Build)]);
    // Verify has no agent of its own: its key goes to that one.
    let mut v = feature("v", vec![repo("api", true)], stage_index(Stage::Verify));
    v.runs.insert(Stage::Build, agent_run(Some("p1"), None));
    assert_eq!(
        super::super::rows::agent_key(&v, Stage::Verify, panes_there(&v, RowCtx::default()))
            .map(|(_, o)| o),
        Some(PanelOutcome::ShowAgent(Stage::Build))
    );
    let mods = ModifiersState {
        ctrl: true,
        shift: true,
        ..ModifiersState::default()
    };
    let mut panel = FeaturePanel {
        slug: "b".into(),
        ..FeaturePanel::default()
    };
    let ctx = RowCtx::default();
    assert_eq!(
        panel.key(&mods, Keysym::B, &f, &[], ctx, &[], &[], &[]),
        Some(PanelOutcome::FreshFixes(true))
    );
    // Fresh agents picked: the next fixes start one.
    f.fresh_fixes = true;
    assert_eq!(
        seen(&f),
        (
            Some("Build agent \u{b7} next fixes: a fresh Claude Code".into()),
            Some(true)
        )
    );
    assert_eq!(
        panel.key(&mods, Keysym::B, &f, &[], ctx, &[], &[], &[]),
        Some(PanelOutcome::FreshFixes(false))
    );
}

#[test]
fn fix_pages_pick_the_agent_fixes_go_to_and_ship_picks_its_own() {
    let chip = |name: &str, lit| AgentChip {
        icon: AgentIcon::from_agent(name),
        name: name.into(),
        lit,
        off: false,
    };
    let chips = vec![chip("Claude Code", true), chip("Cursor", false)];
    let state = PanelState {
        picks: chips.clone(),
        fix_picks: chips.clone(),
        fix_model: Some("Model: default".into()),
        ..PanelState::default()
    };
    let cards = |f: &Feature, stage: Stage| {
        let actions = page_actions(f, stage, RowCtx::default());
        let page = stage_page(f, stage, &state, &actions, 2_000);
        (page.sections.iter())
            .filter_map(|s| match s {
                PageSection::Agent {
                    stage,
                    name,
                    status,
                    picks,
                    ..
                } => Some((*stage, name.clone(), status.clone(), picks.len())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // AI review, Build done: the reviewer's card, then the fixes'.
    let mut f = feature("b", vec![repo("api", true)], 5);
    assert!(keys::fix_page(&f, Stage::AiReview));
    f.runs.insert(Stage::Build, agent_run(None, None));
    assert_eq!(
        cards(&f, Stage::AiReview),
        [
            (Stage::AiReview, String::new(), String::new(), 2),
            (
                Stage::Build,
                "Claude Code".into(),
                "Build agent \u{b7} next fixes: a fresh Claude Code".into(),
                2
            ),
        ]
    );
    // The keys pick the reviewer, the fixes' agent from the findings.
    assert_eq!(
        keys::keyed_stage(&f, Stage::AiReview, false),
        Some(Stage::AiReview)
    );
    assert_eq!(
        keys::keyed_stage(&f, Stage::AiReview, true),
        Some(Stage::Build)
    );
    // None built it: the card only says where fixes go.
    f.runs.remove(&Stage::Build);
    let fixes = (Stage::Build, String::new(), "Fixes".into(), 2);
    assert_eq!(cards(&f, Stage::AiReview)[1], fixes);
    // Verify has no agent of its own: its keys pick the fixes'.
    let f = feature("b", vec![repo("api", true)], 4);
    assert_eq!(cards(&f, Stage::Verify), [fixes]);
    assert_eq!(
        keys::keyed_stage(&f, Stage::Verify, false),
        Some(Stage::Build)
    );
    // Ship picks the agent writing its summary.
    let f = feature("b", vec![repo("api", true)], 8);
    assert_eq!(f.current(), Some(Stage::Ship));
    assert_eq!(
        cards(&f, Stage::Ship),
        [(
            Stage::Ship,
            String::new(),
            "Summary and conflicts agent".into(),
            2
        )]
    );
    assert_eq!(keys::keyed_stage(&f, Stage::Ship, false), Some(Stage::Ship));
}

#[test]
fn a_stage_ahead_shows_its_chips_and_a_restart_names_the_other_agent() {
    let chips = vec![
        AgentChip {
            icon: AgentIcon::from_agent("Claude Code"),
            name: "Claude Code".into(),
            lit: false,
            off: false,
        },
        AgentChip {
            icon: AgentIcon::from_agent("Cursor"),
            name: "Cursor".into(),
            lit: true,
            off: false,
        },
    ];
    let state = PanelState {
        picks: chips.clone(),
        ..PanelState::default()
    };
    let mut f = feature("a", vec![repo("r", true)], 0);
    // Not reached yet: only the chips, no head.
    let page = stage_page(&f, Stage::Build, &state, &[], 2_000);
    let [PageSection::Agent { name, picks, .. }] = page.sections.as_slice() else {
        panic!("{:?}", page.sections);
    };
    assert!(name.is_empty());
    assert_eq!(picks, &chips);
    // Run by another: the restart says who comes next.
    let mut f2 = feature("b", vec![repo("r", true)], 3);
    f2.runs.insert(
        Stage::Build,
        feature::agents::StageRun {
            agent: "Claude Code".into(),
            ..Default::default()
        },
    );
    let actions = page_actions(&f2, Stage::Build, RowCtx::default());
    let page = stage_page(&f2, Stage::Build, &state, &actions, 2_000);
    let restart = |page: &StagePage| {
        (page.buttons.iter())
            .find(|b| b.label.starts_with("Restart"))
            .map(|b| b.label.clone())
    };
    assert_eq!(restart(&page).as_deref(), Some("Restart with Cursor"));
    // The agent that runs is the one picked: nothing to say.
    f2.runs.get_mut(&Stage::Build).unwrap().agent = "Cursor".into();
    let actions = page_actions(&f2, Stage::Build, RowCtx::default());
    let page = stage_page(&f2, Stage::Build, &state, &actions, 2_000);
    assert_eq!(restart(&page).as_deref(), Some("Restart"));
    // No chips, no card on a stage without a run.
    f.status = Status::Abandoned;
    let page = stage_page(&f, Stage::Build, &PanelState::default(), &[], 2_000);
    assert!(page.sections.is_empty(), "{:?}", page.sections);
}

#[test]
fn ctrl_shift_a_asks_for_the_next_agent_on_an_agent_stage_only() {
    let f = feature("a", vec![repo("r", true)], 0);
    let mut panel = FeaturePanel {
        slug: "a".into(),
        ..FeaturePanel::default()
    };
    let mods = ModifiersState {
        ctrl: true,
        shift: true,
        ..ModifiersState::default()
    };
    let ctx = RowCtx::default();
    let press = |p: &mut FeaturePanel| p.key(&mods, Keysym::A, &f, &[], ctx, &[], &[], &[]);
    assert_eq!(
        press(&mut panel),
        Some(PanelOutcome::CycleAgent(Stage::Discover))
    );
    panel.pick(&f, Stage::Verify);
    assert_eq!(press(&mut panel), None);
}

#[test]
fn alt_shift_a_asks_for_the_model_on_an_agent_stage_only() {
    let f = feature("a", vec![repo("r", true)], 0);
    let mut panel = FeaturePanel {
        slug: "a".into(),
        ..FeaturePanel::default()
    };
    // Alt+Shift+A: its own key, off the setup log's Ctrl+Shift+I. Shift
    // comes with the unshifted sym (K8).
    let mods = ModifiersState {
        alt: true,
        shift: true,
        ..ModifiersState::default()
    };
    let ctx = RowCtx::default();
    let press = |p: &mut FeaturePanel| p.key(&mods, Keysym::a, &f, &[], ctx, &[], &[], &[]);
    assert_eq!(
        press(&mut panel),
        Some(PanelOutcome::PickModel(Stage::Discover))
    );
    panel.pick(&f, Stage::Verify);
    assert_eq!(press(&mut panel), None);
}

#[test]
fn alt_shift_e_asks_for_the_effort_on_an_agent_stage_only() {
    let f = feature("a", vec![repo("r", true)], 0);
    let mut panel = FeaturePanel {
        slug: "a".into(),
        ..FeaturePanel::default()
    };
    let mods = ModifiersState {
        alt: true,
        shift: true,
        ..ModifiersState::default()
    };
    let ctx = RowCtx::default();
    let press = |p: &mut FeaturePanel| p.key(&mods, Keysym::e, &f, &[], ctx, &[], &[], &[]);
    assert_eq!(
        press(&mut panel),
        Some(PanelOutcome::PickEffort(Stage::Discover))
    );
    panel.pick(&f, Stage::Verify);
    assert_eq!(press(&mut panel), None);
}

#[test]
fn the_model_button_and_its_key_show_where_gerdr_can_tell_a_model() {
    let f = feature("a", vec![repo("r", true)], 0);
    let chip = AgentChip {
        icon: AgentIcon::from_agent("Claude Code"),
        name: "Claude Code".into(),
        lit: true,
        off: false,
    };
    let state = |model: Option<&str>| PanelState {
        picks: vec![chip.clone()],
        model: model.map(str::to_owned),
        ..PanelState::default()
    };
    let label_on = |state: &PanelState| {
        let page = stage_page(&f, Stage::Build, state, &[], 2_000);
        let [PageSection::Agent { model, .. }] = page.sections.as_slice() else {
            panic!("{:?}", page.sections);
        };
        model.clone()
    };
    assert_eq!(label_on(&state(None)), None);
    assert_eq!(
        label_on(&state(Some("Model: opus"))).as_deref(),
        Some("Model: opus")
    );
    assert_eq!(model_label(None), "Model: default");
    assert_eq!(model_label(Some("opus")), "Model: opus");

    let panel = FeaturePanel {
        slug: "a".into(),
        ..FeaturePanel::default()
    };
    let hints = |model| {
        let choices = AgentChoices {
            picks: &[],
            model,
            place: false,
            ..AgentChoices::default()
        };
        tab_hints(
            &panel,
            &f,
            Stage::Discover,
            &[],
            RowCtx::default(),
            choices,
            &[],
            &[],
            &[],
        )
    };
    let shown = |hints: &[(String, String)]| hints.iter().any(|(k, _)| k == MODEL_KEY);
    assert!(shown(&hints(true)));
    assert!(!shown(&hints(false)));
}

/// `f` with a run of Plan's agent on another machine.
fn on_a_machine() -> Feature {
    let mut f = feature("a", vec![repo("r", true)], 0);
    f.tick(1, "you", None);
    f.runs.insert(
        Stage::Plan,
        feature::agents::StageRun {
            n: 1,
            agent: "Claude Code".into(),
            pane: Some("m/w1:p1".into()),
            machine: Some("m".into()),
            ..Default::default()
        },
    );
    f
}

#[test]
fn a_stage_placed_on_a_machine_says_so_and_offers_its_button() {
    let f = on_a_machine();
    let mut actions = page_actions(&f, Stage::Plan, RowCtx::default());
    let at = actions.len();
    actions.extend(place_action(Some("Runs on box"), Stage::Plan));
    assert_eq!(
        actions[at].1,
        PanelOutcome::CycleMachine(Stage::Plan),
        "the button acts on where the next agent runs"
    );
    assert_eq!(place_action(None, Stage::Plan), None);
    // What runs there can be stopped; what runs here closes with its tab.
    let stop = stop_action(&f, Stage::Plan).map(|(_, outcome)| outcome);
    assert_eq!(stop, Some(PanelOutcome::StopOnMachine(Stage::Plan)));
    assert_eq!(stop_action(&f, Stage::Build), None);
    let status_of = |machine_line| {
        let state = PanelState {
            machine_line,
            ..PanelState::default()
        };
        let page = stage_page(&f, Stage::Plan, &state, &actions, 2_000);
        (page.sections.iter()).find_map(|s| match s {
            PageSection::Agent {
                status, buttons, ..
            } => Some((status.clone(), buttons.contains(&at))),
            _ => None,
        })
    };
    let (status, held) = status_of(Some(("on box".to_owned(), false))).unwrap();
    assert!(status.ends_with("\u{b7} on box"), "{status}");
    assert!(held, "the button is on the agent's card");
    // Out of reach, nothing else is known of the agent.
    let (status, _) = status_of(Some(("box can't be reached".to_owned(), true))).unwrap();
    assert_eq!(status, "box can't be reached");
}

#[test]
fn a_card_says_where_its_agent_runs() {
    let f = on_a_machine();
    let line = |machine| {
        let state = LineState {
            probe: None,
            shipping: false,
            checks: false,
            setup: None,
            verify: None,
            manual_gate: None,
            code_counts: None,
            machine,
            agent: None,
            refused: None,
        };
        card_line(&f, Some(Stage::Plan), &state, 2_000)
    };
    let on = line(Some(("on box".to_owned(), false)));
    assert!(
        on.starts_with("Plan \u{b7} ") && on.ends_with(" \u{b7} on box"),
        "{on}"
    );
    assert_eq!(
        line(Some(("box can't be reached".to_owned(), true))),
        "Plan \u{b7} box can't be reached"
    );
}

#[test]
fn the_footer_offers_a_machine_only_with_one_to_pick() {
    let f = feature("a", vec![repo("r", true)], 0);
    let panel = FeaturePanel {
        slug: "a".into(),
        ..FeaturePanel::default()
    };
    let shown = |place| {
        let choices = AgentChoices {
            picks: &[],
            model: false,
            place,
            ..AgentChoices::default()
        };
        let hints = tab_hints(
            &panel,
            &f,
            Stage::Discover,
            &[],
            RowCtx::default(),
            choices,
            &[],
            &[],
            &[],
        );
        hints.iter().any(|(k, _)| k == "Ctrl+Shift+W")
    };
    assert!(shown(true));
    assert!(!shown(false));
}

#[test]
fn a_record_from_before_machines_loads_and_a_placed_run_round_trips() {
    let mut f = feature("a", vec![repo("r", true)], 0);
    let json = serde_json::to_string(&f).unwrap();
    assert!(!json.contains("stage_machines"), "{json}");
    f.stage_machines.insert(Stage::Build, "m".into());
    f.runs = on_a_machine().runs;
    let json = serde_json::to_string(&f).unwrap();
    assert_eq!(serde_json::from_str::<Feature>(&json).unwrap(), f);
    let run = feature::agents::StageRun::default();
    let json = serde_json::to_string(&run).unwrap();
    assert!(!json.contains("machine"), "{json}");
}

#[test]
fn the_feature_keys_old_record_has_no_picks_and_a_pick_round_trips() {
    let mut f = feature("a", vec![repo("r", true)], 0);
    let json = serde_json::to_string(&f).unwrap();
    assert!(!json.contains("stage_agents"), "{json}");
    assert!(!json.contains("stage_models"), "{json}");
    assert!(!json.contains("stage_efforts"), "{json}");
    f.stage_agents.insert(Stage::Plan, "Cursor".into());
    (f.stage_models.entry(Stage::Plan).or_default()).insert("Cursor".into(), "gpt-5.2".into());
    (f.stage_efforts.entry(Stage::Plan).or_default()).insert("Claude Code".into(), "max".into());
    let json = serde_json::to_string(&f).unwrap();
    assert!(json.contains("stage_efforts"), "{json}");
    assert_eq!(serde_json::from_str::<Feature>(&json).unwrap(), f);
}

/// A Manual test round `n`, over at `ended` unless open, its fixes gone
/// with the code read at `from` when given.
/// An item asked of an open round is "in fix plan" until its fixes go,
/// whichever stage asked it (Verify's checks, Manual test's criteria).
#[test]
fn asked_items_are_in_the_fix_plan_until_the_fixes_go() {
    let mut round = manual_round(1, None, None);
    for (phase, word) in [
        (FixPhase::Planning, "in fix plan"),
        (FixPhase::Ready, "in fix plan"),
        (FixPhase::Fixing, "being fixed"),
    ] {
        round = round.at(phase);
        assert_eq!(sent_now(&round), word, "{phase:?}");
    }
}

/// The round cards of `f`'s Manual test page, with their buttons' labels.
fn round_cards_of(f: &Feature, state: &PanelState) -> Vec<(chrome::RoundCard, Vec<String>)> {
    let ctx = state.ctx;
    let mut actions = stage_actions(f, Stage::ManualTest, ctx, &[], &state.criteria, &[]);
    actions.extend(round_plan_actions(f, Stage::ManualTest, state.probe));
    let page = stage_page(f, Stage::ManualTest, state, &actions, 4_000);
    (page.sections.iter())
        .filter_map(|s| match s {
            PageSection::Round(card) => Some(card.clone()),
            _ => None,
        })
        .map(|card| {
            let labels = (card.buttons.iter())
                .map(|&i| page.buttons[i].label.clone())
                .collect();
            (card, labels)
        })
        .collect()
}

#[test]
fn manual_tests_page_lists_every_round_newest_first_with_its_diff() {
    let mut f = feature("g", vec![repo("api", true)], Stage::ManualTest as usize);
    assert_eq!(f.current(), Some(Stage::ManualTest));
    for n in 1..=3 {
        f.fix_asked.insert(n, Stage::ManualTest);
    }
    // Round 1 was read before its fixes, round 2 wasn't; 3 is open.
    f.past_rounds = vec![
        manual_round(1, Some(2_000), Some("a1")),
        manual_round(2, Some(3_000), None),
    ];
    f.last_fix_round = None;
    f.fix_round = Some(manual_round(3, None, Some("a3")));
    f.fix_rounds = 3;
    let state = PanelState::default();
    let cards = round_cards_of(&f, &state);
    let labels: Vec<&str> = cards.iter().map(|(c, _)| c.label.as_str()).collect();
    assert_eq!(labels, ["Fix round 3", "Fix round 2", "Fix round 1"]);
    // The open one shows all of it, at work; the rest fold.
    let opened: Vec<bool> = cards.iter().map(|(c, _)| c.open).collect();
    assert_eq!(opened, [true, false, false]);
    assert_eq!(cards[0].0.dot, Dot::Working);
    assert_eq!(cards[2].0.dot, Dot::Done);
    assert_eq!(cards[2].0.state.text, "1 of 1 made");
    // Only a round read before its fixes has a diff.
    assert!(cards[0].1.contains(&"Diff".to_owned()));
    assert!(!cards[1].1.contains(&"Diff".to_owned()));
    assert_eq!(cards[2].1, ["Diff", "Show"]);
    assert_eq!(
        cards[1].0.changed,
        ["not known: the code wasn't read before the fixes went"]
    );
    // Who asked, who made them and when, and what it was asked as said
    // then.
    let meta = &cards[2].0.meta;
    assert!(meta.starts_with("asked by Manual test "), "{meta}");
    assert!(
        meta.contains("made by the Build agent (Claude Code)"),
        "{meta}"
    );
    assert!(meta.ends_with("took 14 min"), "{meta}");
    // The open one, its plan pending, is the Build agent's too.
    if let Some(open) = f.fix_round.as_mut() {
        open.trail.agent.clear();
    }
    f.runs.insert(Stage::Build, agent_run(None, None));
    let pending = round_cards_of(&f, &state);
    let meta = &pending[0].0.meta;
    assert!(
        meta.contains("made by the Build agent (Claude Code)"),
        "{meta}"
    );
    let asked = &cards[0].0.asked[0];
    assert_eq!(asked.title, "Save keeps the title");
    assert_eq!(asked.note, "the title went back (1 screenshot)");
    // How it stands now goes on the newest round asking it only.
    assert!(asked.now.is_some());
    assert!(cards[2].0.asked[0].now.is_none());
    // Its fixes, from the plan until the build log lists them.
    assert_eq!(cards[0].0.fixes, [(false, "Keep the title".to_owned())]);
}

#[test]
fn a_fix_round_card_folds_and_opens_by_its_button_and_all_by_alt_e() {
    let mut f = feature("g", vec![repo("api", true)], Stage::ManualTest as usize);
    for n in 1..=2 {
        f.fix_asked.insert(n, Stage::ManualTest);
    }
    f.past_rounds = vec![manual_round(1, Some(2_000), Some("a1"))];
    f.last_fix_round = Some(manual_round(2, Some(3_000), Some("a2")));
    f.fix_rounds = 2;
    let mut panel = FeaturePanel::default();
    let open = |panel: &FeaturePanel| -> Vec<bool> {
        let state = PanelState {
            fix_rounds_flipped: panel.fix_rounds_flipped.clone(),
            ..PanelState::default()
        };
        round_cards_of(&f, &state)
            .iter()
            .map(|(c, _)| c.open)
            .collect()
    };
    // Both over: folded in the history.
    assert_eq!(open(&panel), [false, false]);
    panel.toggle_fix_round(1);
    assert_eq!(open(&panel), [false, true]);
    panel.toggle_rounds(&f, Stage::ManualTest);
    assert_eq!(open(&panel), [false, false]);
    panel.toggle_rounds(&f, Stage::ManualTest);
    assert_eq!(open(&panel), [true, true]);
    // The last round keeps its own buttons first: sent again by name.
    let state = PanelState {
        fix_rounds_flipped: panel.fix_rounds_flipped.clone(),
        ..PanelState::default()
    };
    let cards = round_cards_of(&f, &state);
    assert_eq!(
        cards[0].1,
        [OPEN_PLAN, "Send fix round 2 again", "Diff", "Hide"]
    );
    assert_eq!(cards[1].1, ["Diff", "Hide"]);
    // Nothing of theirs is left for the title row.
    let actions = stage_actions(&f, Stage::ManualTest, state.ctx, &[], &[], &[]);
    let page = stage_page(&f, Stage::ManualTest, &state, &actions, 4_000);
    let held: Vec<usize> = (page.sections.iter())
        .filter_map(|s| match s {
            PageSection::Round(card) => Some(card.buttons.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    for (i, (_, outcome)) in actions.iter().enumerate() {
        if matches!(
            outcome,
            PanelOutcome::ReviewFixPlan | PanelOutcome::ResendFixes | PanelOutcome::RoundDiff(_)
        ) {
            assert!(held.contains(&i), "{outcome:?} isn't on a card");
        }
    }
}

#[test]
fn a_criterion_a_round_asked_says_how_it_stands_since() {
    use crate::feature::manual::{Check, ManualTest, Verdict};
    let mut f = feature("g", vec![repo("api", true)], Stage::ManualTest as usize);
    let round = manual_round(1, Some(2_000), Some("a1"));
    let check = |state, sent, made, at| Check {
        id: "AC-1".into(),
        text: "t".into(),
        state,
        note: String::new(),
        at,
        sent,
        patch: String::new(),
        made,
        shots: Vec::new(),
        again: false,
    };
    let now = |f: &Feature| asked_now(f, &round, "AC-1", false).map(|l| l.text);
    assert_eq!(now(&f).as_deref(), Some("not tried since"));
    let mut with = |k: Check| {
        f.manual = Some(ManualTest {
            patch: String::new(),
            checks: vec![k],
            ..ManualTest::default()
        });
        now(&f)
    };
    assert_eq!(
        with(check(Verdict::Pass, false, false, 2_100)).as_deref(),
        Some("passed since")
    );
    assert_eq!(
        with(check(Verdict::Fail, true, true, 900)).as_deref(),
        Some("fix made: try it again")
    );
    assert_eq!(
        with(check(Verdict::Fail, false, false, 2_100)).as_deref(),
        Some("failed again")
    );
}

#[test]
fn a_rounds_state_and_time_read_short() {
    let mut round = manual_round(1, Some(2_000), None);
    assert_eq!(
        round_state_words(&round, 2_000 + 720),
        "1 of 1 made 12m ago"
    );
    round.trail.dropped = Some(2_000);
    assert_eq!(round_state_words(&round, 2_060), "dropped 1m ago");
    assert_eq!(took(0, 30), "1 min");
    assert_eq!(took(0, 3_600), "1 h");
    assert_eq!(took(0, 3_900), "1 h 5 min");
}

#[test]
fn verifys_rounds_say_how_each_failed_check_did_since() {
    let mut f = verified(false);
    assert_eq!(f.current(), Some(Stage::Verify));
    let failed = |c: &str| format!("api: `{c}` exited with 1");
    f.verify_fixes = vec![VerifyFix {
        round: 1,
        run: 1,
        at: 1_500,
        agent: "Claude Code".into(),
        failures: vec![failed("test"), failed("lint")],
        why: vec!["boom".into()],
        dropped: false,
        next: Some((2, false)),
    }];
    f.fix_asked.insert(1, Stage::Verify);
    let mut round = manual_round(1, Some(2_000), Some("a1"));
    round.stage = Stage::Verify;
    round.trail.asked = Vec::new();
    round.trail.agent = String::new();
    f.past_rounds = vec![round];
    f.fix_rounds = 1;
    let state = PanelState::default();
    let mut actions = stage_actions(&f, Stage::Verify, state.ctx, &[], &[], &[]);
    actions.extend(round_plan_actions(&f, Stage::Verify, None));
    let page = stage_page(&f, Stage::Verify, &state, &actions, 4_000);
    let cards: Vec<&chrome::RoundCard> = (page.sections.iter())
        .filter_map(|s| match s {
            PageSection::Round(card) => Some(card),
            _ => None,
        })
        .collect();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].label, "Fix round 1");
    let asked: Vec<(&str, &str, Option<&str>)> = (cards[0].asked.iter())
        .map(|a| {
            (
                a.title.as_str(),
                a.note.as_str(),
                a.now.as_ref().map(|l| l.text.as_str()),
            )
        })
        .collect();
    assert_eq!(
        asked,
        [
            (
                failed("test").as_str(),
                "boom",
                Some("failed again in run 2")
            ),
            (failed("lint").as_str(), "", Some("passed in run 2")),
        ]
    );
    let meta = &cards[0].meta;
    assert!(meta.starts_with("asked by Verify"), "{meta}");
    assert!(
        meta.contains("made by the Build agent (Claude Code) \u{b7} run 1 failed "),
        "{meta}"
    );
    assert!(meta.ends_with("run 2 failed"), "{meta}");
    // One from before rounds were kept stands in by its number.
    f.past_rounds.clear();
    f.verify_fixes[0].dropped = true;
    let rounds = card_rounds(&f, Stage::Verify, None);
    assert_eq!(rounds.len(), 1);
    assert_eq!(rounds[0].trail.dropped, Some(1_500));
}

#[test]
fn a_round_held_on_a_page_it_wasnt_asked_by_still_gets_a_card() {
    // Verify's failures sent from Manual test: the round is Verify's, its
    // buttons Manual test's.
    let f = feature("g", vec![repo("api", true)], Stage::ManualTest as usize);
    let mut f = in_round(f, Stage::ManualTest, FixPhase::Ready);
    f.fix_asked.insert(1, Stage::Verify);
    f.fix_rounds = 1;
    let state = PanelState::default();
    let cards = round_cards_of(&f, &state);
    assert_eq!(cards.len(), 1);
    assert!(
        cards[0].1.contains(&"Review".to_owned()),
        "{:?}",
        cards[0].1
    );
}

#[test]
fn builds_page_lists_every_round_as_a_card_with_its_ticks() {
    let mut f = feature("b", vec![repo("api", true)], 4);
    f.fix_asked = BTreeMap::from([
        (1, Stage::AiReview),
        (2, Stage::CodeReview),
        (3, Stage::Verify),
    ]);
    // 1 over and kept whole, 3 only in Verify's record, 2 open.
    let mut one = manual_round(1, Some(2_000), Some("a1"));
    one.stage = Stage::AiReview;
    one.trail.asked = Vec::new();
    f.past_rounds = vec![one];
    f.verify_fixes = vec![verify_fix(3, 2)];
    let mut two = manual_round(2, None, None);
    two.stage = Stage::CodeReview;
    two.trail = Default::default();
    f.fix_round = Some(two.at(FixPhase::Planning));
    f.fix_rounds = 3;
    let mut read = probe(None);
    read.docs.fix_rounds = vec![(1, vec![(true, "r1-1".to_owned())])];
    read.docs.plans.insert(1);
    let state = PanelState {
        probe: Some(&read),
        ..PanelState::default()
    };
    let mut actions = stage_actions(&f, Stage::Build, state.ctx, &[], &[], &[]);
    actions.extend(round_plan_actions(&f, Stage::Build, state.probe));
    let page = stage_page(&f, Stage::Build, &state, &actions, 4_000);
    let cards: Vec<&chrome::RoundCard> = (page.sections.iter())
        .filter_map(|s| match s {
            PageSection::Round(card) => Some(card),
            _ => None,
        })
        .collect();
    // Newest first, each by its one name; who asked is on its meta line.
    let labels: Vec<&str> = cards.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Fix round 3", "Fix round 2", "Fix round 1"]);
    assert!(
        cards[2].meta.starts_with("asked by AI review"),
        "{}",
        cards[2].meta
    );
    // The open one shows open whatever its number.
    let opened: Vec<bool> = cards.iter().map(|c| c.open).collect();
    assert_eq!(opened, [false, true, false]);
    assert_eq!(cards[1].dot, Dot::Working);
    // The build log's ticks, and the plan and diff of one over.
    assert_eq!(cards[2].fixes, [(true, "r1-1".to_owned())]);
    let held = |card: &chrome::RoundCard| -> Vec<String> {
        (card.buttons.iter())
            .map(|&i| page.buttons[i].label.clone())
            .collect()
    };
    assert_eq!(held(cards[2]), ["Diff", "Open plan", "Show"]);
    // Verify's from before rounds were kept: what failed, and why.
    assert_eq!(cards[0].asked.len(), 2);
    assert_eq!(cards[0].asked[0].note, "FAIL auth");
    // Nothing of the old lists is left.
    assert!(!page.sections.iter().any(|s| matches!(s,
        PageSection::Lines { label, .. } if label == "Verify failures")));
    // On AI review's page the same round reads by the same name.
    let page = stage_page(&f, Stage::AiReview, &state, &[], 4_000);
    assert!(page.sections.iter().any(|s| matches!(s,
        PageSection::Round(c) if c.label == "Fix round 1")));
}

#[test]
fn plan_reviews_final_plan_shows_first_holding_its_diff_and_no_run_cards() {
    use crate::feature::plan_review::{self, PlanReview, RunRecord};
    let stage = Stage::PlanReview;
    let mut f = feature("p", vec![repo("api", true)], stage_index(stage));
    assert_eq!(f.current(), Some(stage));
    let mut review = PlanReview::default();
    let raws = |text: &str| plan_review::parse(text).unwrap();
    let got = plan_review::import(
        &mut review,
        1,
        raws(r#"{"suggestions": [{"kind": "question", "plan": "M1", "title": "A?", "why": "w"}]}"#),
    );
    plan_review::keep_run(
        &mut review,
        RunRecord {
            n: 1,
            at: 1_000,
            agent: "Codex".into(),
            raised: got.ids.clone(),
            new: got.new,
            ..RunRecord::default()
        },
    );
    review.stamp = Some((1, 1));
    f.plan_review = Some(review);
    let mut read = probe(None);
    read.docs.written.insert(stage);
    read.docs
        .previews
        .insert(stage, std::sync::Arc::new(Vec::new()));
    let state = PanelState {
        probe: Some(&read),
        ctx: wrote(&[stage]),
        ..PanelState::default()
    };
    let actions = round_plan_actions(&f, stage, state.probe);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].1, PanelOutcome::PlanChanges);
    let page = stage_page(&f, stage, &state, &actions, 1_120);
    // The suggestion cards say it all: no card per review run.
    assert!(
        !page
            .sections
            .iter()
            .any(|s| matches!(s, PageSection::Round(_)))
    );
    let Some(PageSection::File { buttons, .. }) =
        (page.sections.iter()).find(|s| matches!(s, PageSection::File { .. }))
    else {
        panic!("{:?}", page.sections);
    };
    let held: Vec<&str> = (buttons.iter())
        .map(|&i| page.buttons[i].label.as_str())
        .collect();
    assert!(held.contains(&"Diff"), "{held:?}");
    // The final plan comes first, its text too, the suggestions under
    // it.
    let at = |is: fn(&PageSection) -> bool| page.sections.iter().position(is);
    let file = at(|s| matches!(s, PageSection::File { .. })).unwrap();
    let text = at(|s| matches!(s, PageSection::Doc { here: true, .. })).unwrap();
    let card = at(|s| matches!(s, PageSection::Finding(_))).unwrap();
    assert!(file < text && text < card, "{:?}", page.sections);
    // No final plan yet: no Diff, and nothing for Alt+E to fold.
    assert!(round_plan_actions(&f, stage, None).is_empty());
    assert!(card_numbers(&f, stage).is_empty());
}

#[test]
fn discover_and_plan_list_their_drafts_as_cards() {
    use crate::feature::{drafts::Draft, fix_round::Asked};
    let stage = Stage::Plan;
    let mut f = feature("p", vec![repo("api", true)], stage_index(stage));
    assert_eq!(f.current(), Some(stage));
    let draft = |k: u32, sent_back: Option<u64>| Draft {
        stage,
        k,
        run: 1,
        agent: "Claude Code".into(),
        model: "opus".into(),
        written: 1_000 * u64::from(k),
        sent_back,
        comments: Vec::new(),
        approved: None,
    };
    let mut one = draft(1, Some(1_500));
    one.comments = vec![Asked {
        id: "C1".into(),
        title: "line 3: Use a queue".into(),
        note: "Why not cron?".into(),
        shots: 0,
    }];
    f.drafts = vec![one, draft(2, None)];
    f.runs.insert(
        stage,
        feature::agents::StageRun {
            n: 1,
            phase: crate::feature::run::Phase::Gate { at: 2_000 },
            ..Default::default()
        },
    );
    let state = PanelState::default();
    let mut actions = stage_actions(&f, stage, state.ctx, &[], &[], &[]);
    actions.extend(round_plan_actions(&f, stage, None));
    let page = stage_page(&f, stage, &state, &actions, 2_120);
    let cards: Vec<&chrome::RoundCard> = (page.sections.iter())
        .filter_map(|s| match s {
            PageSection::Round(card) => Some(card),
            _ => None,
        })
        .collect();
    let labels: Vec<&str> = cards.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Draft 2", "Draft 1"]);
    assert_eq!(cards[0].state.text, "ready for review");
    // The user's turn: the yellow dot.
    assert_eq!(cards[0].dot, Dot::Blocked);
    assert_eq!(cards[1].state.text, "sent back with 1 comment");
    // Sent back is over, not done: no green dot.
    assert_eq!(cards[1].dot, Dot::Unknown);
    assert_eq!(cards[1].asked_caption, "Comments sent back");
    assert_eq!(cards[1].asked[0].note, "Why not cron?");
    assert_eq!(cards[0].meta, "Claude Code (opus) \u{b7} written 2m ago");
    let held = |card: &chrome::RoundCard| -> Vec<&str> {
        (card.buttons.iter())
            .map(|&i| page.buttons[i].label.as_str())
            .collect()
    };
    // The first has nothing before it to show changes against.
    assert_eq!(held(cards[0]), ["Diff", "Hide"]);
    assert_eq!(held(cards[1]), ["Show"]);
    assert!(
        actions
            .iter()
            .any(|(_, o)| *o == PanelOutcome::DraftChanges(stage, 2))
    );
    // Sent back again and being rewritten: the newest says so.
    let mut back = f.clone();
    back.drafts[1].sent_back = Some(2_100);
    back.runs.get_mut(&stage).unwrap().phase = crate::feature::run::Phase::default();
    let page = stage_page(&back, stage, &state, &actions, 2_120);
    let newest = page.sections.iter().find_map(|s| match s {
        PageSection::Round(card) => Some(card),
        _ => None,
    });
    assert_eq!(
        newest.unwrap().state.text,
        "sent back \u{b7} being written again"
    );
    assert_eq!(newest.unwrap().dot, Dot::Working);
    // Alt+E folds them all, then opens them all.
    let mut panel = FeaturePanel::default();
    panel.toggle_rounds(&f, stage);
    assert_eq!(panel.fix_rounds_flipped, BTreeSet::from([2]));
}

/// A pull request's review has its recap on Ship too: the stages it went
/// through, from AI review on, Verify once run here, and no summary, as its
/// text is the user's.
#[test]
fn a_review_recaps_its_own_stages_on_ship() {
    let mut f = feature("pr-12", vec![repo("api", true)], Stage::ALL.len() - 1);
    f.kind = feature::Kind::PrReview(vec![feature::pr::PullRef {
        repo: "api".into(),
        number: 12,
        url: "https://github.com/o/r/pull/12".into(),
        ..Default::default()
    }]);
    let state = PanelState::default();
    let names = |f: &Feature| {
        let page = stage_page(f, Stage::Ship, &state, &[], 2_060);
        let Some(PageSection::Recap(recap)) =
            (page.sections.iter()).find(|s| matches!(s, PageSection::Recap(_)))
        else {
            panic!("no recap: {:?}", page.sections);
        };
        assert!(recap.summary.is_empty() && recap.summary_note.is_none());
        let names: Vec<String> = recap.stages.iter().map(|(n, _)| n.clone()).collect();
        names
    };
    assert_eq!(
        names(&f),
        ["Verify", "AI review", "Code review", "Manual test"]
    );
    // Its CI's Verify wasn't run here.
    if let Some(mark) = f.marks.get_mut(&Stage::Verify) {
        mark.by = feature::pr::BY.into();
    }
    assert_eq!(names(&f), ["AI review", "Code review", "Manual test"]);
}

#[test]
fn checks_failing_on_a_pull_request_go_to_build_from_its_card() {
    use crate::{
        feature::{Pr, RepoPlan, ShipDone, pr::CiCheck},
        github::ci::CiState,
    };
    let root = std::env::temp_dir().join(format!("gerdr-ship-ci-{}", std::process::id()));
    let mut repos = Vec::new();
    for name in ["api", "web"] {
        let mut r = repo(name, true);
        r.worktree = root.join(name);
        std::fs::create_dir_all(&r.worktree).unwrap();
        repos.push(r);
    }
    let mut f = feature("s", repos, Stage::ALL.len());
    f.status = Status::Done;
    for (n, name) in ["api", "web"].into_iter().enumerate() {
        f.ship_ran(ShipDone {
            at: 1_900,
            repo: name.into(),
            step: ShipStep::Push,
            sha: Some(format!("{name}-head")),
            url: None,
            undone: None,
        });
        f.ship_plan
            .repos
            .insert(name.into(), RepoPlan::new(Route::Pr));
        let url = format!("https://github.com/o/{name}/pull/{n}");
        f.ship_ran(ShipDone {
            at: 1_901,
            repo: name.into(),
            step: ShipStep::OpenPr,
            sha: None,
            url: Some(url.clone()),
            undone: None,
        });
        f.shipping.prs.push(Pr {
            repo: name.into(),
            url,
        });
    }
    let mut found = check(&[], &["api", "web"], &[]).unwrap();
    found.repos[0].head = Some("api-head".into());
    found.repos[1].head = Some("web-head".into());
    let mut p = probe(Some(found));
    let failed = |name: &str, link: &str| CiCheck {
        name: name.into(),
        state: CiState::Failed,
        link: Some(link.into()),
    };
    let pr = |checks| {
        Ok(ship::PrState {
            state: "OPEN".into(),
            failed: 1,
            checks,
            ..ship::PrState::default()
        })
    };
    // api's tests failed on GitHub Actions; web's deploy elsewhere.
    let run = "https://github.com/o/api/actions/runs/77/job/9";
    p.prs = Some(BTreeMap::from([
        ("api".to_owned(), pr(vec![failed("test", run)])),
        (
            "web".to_owned(),
            pr(vec![failed("deploy", "https://ci.example/5")]),
        ),
    ]));
    let ctx = RowCtx {
        ship_read: true,
        ..RowCtx::default()
    };
    let of = |f: &Feature, p: &Probe, repo: Option<&str>| -> Vec<(&'static str, PanelOutcome)> {
        (ship_keys(f, ctx, Some(p), repo).into_iter())
            .filter(|k| {
                matches!(
                    k.outcome,
                    PanelOutcome::FixCi(..) | PanelOutcome::RerunShipCi(_)
                )
            })
            .map(|k| (k.chord, k.outcome))
            .collect()
    };
    // One round takes both: the first card's, or the selected one's.
    assert_eq!(
        of(&f, &p, None),
        [
            ("Ctrl+Enter", PanelOutcome::FixCi("api".into(), false)),
            ("Ctrl+Shift+Enter", PanelOutcome::FixCi("api".into(), true)),
            ("Alt+R", PanelOutcome::RerunShipCi("api".into())),
        ]
    );
    // web's check isn't an Actions run: nothing runs it again from here.
    assert_eq!(
        of(&f, &p, Some("web")),
        [
            ("Ctrl+Enter", PanelOutcome::FixCi("web".into(), false)),
            ("Ctrl+Shift+Enter", PanelOutcome::FixCi("web".into(), true)),
        ]
    );
    let keys = ship_keys(&f, ctx, Some(&p), None);
    let fix = keys.iter().find(|k| k.chord == "Ctrl+Enter").unwrap();
    assert_eq!(fix.what, "fix all CI");
    // Keys come as their own symbol (checklist K8).
    let alt = ModifiersState {
        alt: true,
        ..ModifiersState::default()
    };
    let rerun = keys
        .iter()
        .find(|k| crate::ui::key_table::is(k.chord, &alt, Keysym::r));
    assert_eq!(rerun.map(|k| k.what.as_str()), Some("rerun failed"));
    // Its card names what failed, and holds its buttons.
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let mut actions = page_actions(&f, Stage::Ship, ctx);
    actions.extend(round_plan_actions(&f, Stage::Ship, Some(&p)));
    let page = stage_page(&f, Stage::Ship, &state, &actions, 2_000);
    let api = (page.sections.iter())
        .find_map(|s| match s {
            PageSection::ShipGroup(g) if g.head == "api" => g.card.clone(),
            _ => None,
        })
        .unwrap();
    assert_eq!(api.dot, Dot::Failed);
    assert_eq!(api.ci, Some(line("failed: test", CheckTone::Failed)));
    let held: Vec<&str> = (api.buttons.iter())
        .map(|b| actions[*b].0.label.as_str())
        .collect();
    assert_eq!(
        held,
        ["Fix all CI", "Plan all CI fixes", "Rerun failed", "Open PR"]
    );
    // Fixes made since the push are Push's: no round for that card.
    let mut moved = p.clone();
    if let Some(check) = moved.ship.as_mut() {
        check.repos[0].head = Some("api-fixed".into());
    }
    let left = of(&f, &moved, None);
    assert_eq!(
        left[0],
        ("Ctrl+Enter", PanelOutcome::FixCi("web".into(), false))
    );
    assert_eq!(keys_what(&f, ctx, &moved, "Ctrl+Enter"), "fix CI");
    // A round open, Ship to do again: Ship waits for it, and no other starts.
    assert!(f.untick(Stage::Ship, 2_000));
    f.fix_round = Some(
        crate::feature::fix_round::FixRound::new(
            2,
            "CI failures",
            root.join("in.md"),
            Stage::Ship,
            0,
        )
        .at(crate::feature::fix_round::FixPhase::Planning),
    );
    assert_eq!(
        of(&f, &p, None),
        [("Alt+R", PanelOutcome::RerunShipCi("api".into()))]
    );
    assert_eq!(
        ship_ask(&f, Some(&p)),
        ShipAsk::Blocked(
            "Can't ship yet: Fix round 2 takes on the CI failures: Ship waits for it".into()
        )
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_base_merged_here_only_and_a_stopped_ship_say_so_with_their_fixes() {
    use crate::feature::{RepoPlan, ShipDone, ShipProblem};
    let root = std::env::temp_dir().join(format!("gerdr-ship-local-{}", std::process::id()));
    let mut r = repo("api", true);
    r.worktree = root.join("api");
    std::fs::create_dir_all(&r.worktree).unwrap();
    let mut f = feature("s", vec![r], Stage::ALL.len());
    f.status = Status::Done;
    // Squashed into main here, its push left unticked.
    f.ship_plan
        .repos
        .insert("api".into(), RepoPlan::new(Route::Merge));
    f.ship_ran(ShipDone {
        at: 1_900,
        repo: "api".into(),
        step: ShipStep::Merge,
        sha: Some("sq".into()),
        url: None,
        undone: None,
    });
    let mut found = check(&[], &["api"], &[]).unwrap();
    found.repos[0].route = Route::Merge;
    found.repos[0].merged = true;
    found.repos[0].unpushed = Some(1);
    let p = probe(Some(found));
    let ctx = RowCtx {
        ship_read: true,
        ..RowCtx::default()
    };
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let page = |f: &Feature, p: &Probe| {
        let mut actions = page_actions(f, Stage::Ship, ctx);
        actions.extend(round_plan_actions(f, Stage::Ship, Some(p)));
        let state = PanelState {
            probe: Some(p),
            ..PanelState::default()
        };
        (stage_page(f, Stage::Ship, &state, &actions, 2_000), actions)
    };
    let (shown, actions) = page(&f, &p);
    let card = |sections: &[PageSection]| {
        (sections.iter())
            .find_map(|s| match s {
                PageSection::ShipGroup(g) if g.head == "api" => g.card.clone(),
                _ => None,
            })
            .unwrap()
    };
    let api = card(&shown.sections);
    assert_eq!(api.dot, Dot::Blocked);
    assert_eq!(
        api.state,
        line(
            "merged into main here only: not on origin",
            CheckTone::Blocker
        )
    );
    let held: Vec<&str> = (api.buttons.iter())
        .map(|b| actions[*b].0.label.as_str())
        .collect();
    assert_eq!(held, ["Push main\u{2026}"]);
    let lines = check_lines(&f, Some(&p), false, 2_000);
    assert_eq!(
        lines[0],
        line(
            "Merged here only, not on origin: main of api",
            CheckTone::Blocker
        )
    );
    assert!(
        !lines.iter().any(|l| l.text.starts_with("Next:")),
        "{lines:?}"
    );
    // Pushed by hand: shipped as far as origin knows.
    let mut pushed = p.clone();
    if let Some(check) = pushed.ship.as_mut() {
        check.repos[0].unpushed = Some(0);
    }
    let (_, actions) = page(&f, &pushed);
    assert!(
        !actions
            .iter()
            .any(|(_, o)| matches!(o, PanelOutcome::PushBase(_)))
    );
    let first = check_lines(&f, Some(&pushed), false, 2_000).remove(0);
    assert_eq!(
        first,
        line("Shipped: every step ticked ran", CheckTone::Note)
    );
    // Shipping stopped: why, and an agent to fix it, planned first.
    f.shipping.problem = Some(ShipProblem {
        at: 1_950,
        why: "Couldn't push main of api: Updates were rejected".into(),
        on_github: false,
    });
    let (shown, actions) = page(&f, &p);
    let stopped = (shown.sections.iter())
        .position(|s| matches!(s, PageSection::Lines { label, .. } if label == "Shipping stopped"));
    let stopped = stopped.expect("a Shipping stopped section");
    let PageSection::Toolbar { groups } = &shown.sections[stopped + 1] else {
        panic!("its buttons follow it");
    };
    let labels: Vec<&str> = (groups[0].1.iter())
        .map(|b| actions[*b].0.label.as_str())
        .collect();
    assert_eq!(labels, ["Plan fix", "Fix directly"]);
    assert_eq!(
        keys_what(&f, ctx, &p, "Ctrl+Shift+Enter"),
        "plan fix",
        "{:?}",
        ship_keys(&f, ctx, Some(&p), None)
    );
    assert_eq!(keys_what(&f, ctx, &p, "Ctrl+Enter"), "fix directly");
    // GitHub refusing a merge: settled there or unticked, no agent's to fix.
    f.shipping.problem = Some(ShipProblem {
        at: 1_950,
        why: "#516 can't merge: it needs an approving review".into(),
        on_github: true,
    });
    let (shown, actions) = page(&f, &p);
    let said = (shown.sections.iter()).find_map(|s| match s {
        PageSection::Lines { label, lines } if label == "Shipping stopped" => Some(lines),
        _ => None,
    });
    let said: Vec<&str> = said.expect("a Shipping stopped section").iter().map(|l| l.text.as_str()).collect();
    assert!(said[1].starts_with("GitHub won't merge it"), "{said:?}");
    assert!(!(actions.iter()).any(|(_, o)| matches!(o, PanelOutcome::FixShipProblem(_))));
    assert_eq!(keys_what(&f, ctx, &p, "Ctrl+Shift+Enter"), "");
    drop(state);
    std::fs::remove_dir_all(&root).unwrap();
}

/// What the footer says of `chord` on Ship's page of `f`.
fn keys_what(f: &Feature, ctx: RowCtx, p: &Probe, chord: &str) -> String {
    (ship_keys(f, ctx, Some(p), None).into_iter())
        .find(|k| k.chord == chord)
        .map_or_else(String::new, |k| k.what)
}

#[test]
fn a_pushed_bases_ci_shows_on_ship_with_its_failed_runs_to_run_again() {
    use crate::{
        feature::{RepoPlan, ShipDone, pr::CiCheck, ship::BaseCi},
        github::ci::CiState,
    };
    // Shipped by merging and pushing main; its worktrees are gone.
    let mut f = feature(
        "s",
        vec![repo("api", true), repo("web", true)],
        Stage::ALL.len(),
    );
    f.status = Status::Done;
    for (name, at) in [("api", 1_000), ("web", 1_000)] {
        f.ship_ran(ShipDone {
            at,
            repo: name.into(),
            step: ShipStep::PushBase,
            sha: Some(format!("{name}0123456789")),
            url: None,
            undone: None,
        });
        f.ship_plan
            .repos
            .insert(name.into(), RepoPlan::new(Route::Merge));
    }
    // Read only while lately pushed.
    assert_eq!(ship::base_pushes(&f, 2_000).len(), 2);
    assert!(ship::base_pushes(&f, 1_000 + ship::BASE_CI_FOR + 1).is_empty());
    let check = |name: &str, state, link: Option<&str>| CiCheck {
        name: name.into(),
        state,
        link: link.map(str::to_owned),
    };
    let ci = |sha: &str, checks| BaseCi {
        base: "main".into(),
        sha: sha.into(),
        checks,
    };
    let mut p = probe(None);
    p.base_ci = Some(BTreeMap::from([
        (
            "api".to_owned(),
            ci(
                "api0123456789",
                Ok(vec![
                    check("lint", CiState::Passed, None),
                    check(
                        "test",
                        CiState::Failed,
                        Some("https://github.com/o/api/actions/runs/5/job/1"),
                    ),
                ]),
            ),
        ),
        (
            "web".to_owned(),
            ci(
                "web0123456789",
                Ok(vec![check("e2e", CiState::Running, None)]),
            ),
        ),
    ]));
    assert_eq!(
        base_ci_lines(Some(&p)),
        [
            line(
                "api: main at api0123 \u{b7} failed: test",
                CheckTone::Failed
            ),
            line(
                "web: main at web0123 \u{b7} 1 check running",
                CheckTone::Note
            ),
        ]
    );
    let ctx = RowCtx::default();
    let keys = ship_keys(&f, ctx, Some(&p), None);
    let rerun = keys.iter().find(|k| k.chord == "Alt+R").unwrap();
    assert_eq!(rerun.outcome, PanelOutcome::RerunShipCi("api".into()));
    assert_eq!(rerun.what, "rerun failed");
    let state = PanelState {
        probe: Some(&p),
        ..PanelState::default()
    };
    let mut actions = page_actions(&f, Stage::Ship, ctx);
    actions.extend(round_plan_actions(&f, Stage::Ship, Some(&p)));
    let page = stage_page(&f, Stage::Ship, &state, &actions, 2_000);
    let at = (page.sections.iter())
        .position(|s| matches!(s, PageSection::Lines { label, .. } if label == "Base CI"))
        .expect("the Base CI lines");
    let Some(PageSection::Toolbar { groups }) = page.sections.get(at + 1) else {
        panic!("no rerun button: {:?}", page.sections);
    };
    let labels: Vec<&str> = (groups[0].1.iter())
        .map(|b| actions[*b].0.label.as_str())
        .collect();
    assert_eq!(labels, ["Rerun failed"]);
    // A read that failed says so, not that nothing ran.
    p.base_ci = Some(BTreeMap::from([(
        "api".to_owned(),
        ci("api0123456789", Err("gh: not signed in".into())),
    )]));
    assert_eq!(
        base_ci_lines(Some(&p))[0].text,
        "api: main at api0123 \u{b7} couldn't read its CI: gh: not signed in"
    );
    assert!(
        !ship_keys(&f, ctx, Some(&p), None)
            .iter()
            .any(|k| k.chord == "Alt+R")
    );
}

/// Skills its stages name that their agents lack show first on the page of
/// the stage it is at, in the warning colour, with the button installing
/// them, and so does a machine they weren't checked on; other pages don't
/// say. A feature from a brief, past Discover, is told on Plan's.
#[test]
fn the_stage_at_warns_of_missing_skills_with_a_button_to_install_them() {
    use crate::feature::skills::Missing;
    let f = feature("s", vec![repo("api", true)], 0);
    let mut probe = probe(None);
    probe.skills.missing = vec![Missing {
        names: vec!["grilling".into(), "tdd".into()],
        there: None,
    }];
    probe.skills.unchecked = vec!["Not checked on desk: it isn't connected".into()];
    let state = PanelState {
        probe: Some(&probe),
        ..PanelState::default()
    };
    let ctx = RowCtx {
        skills_missing: true,
        ..RowCtx::default()
    };
    let actions = page_actions(&f, Stage::Discover, ctx);
    let at = (actions.iter())
        .position(|(b, o)| *o == PanelOutcome::InstallSkills && b.label == "Install skills")
        .expect("Install skills");
    let page = stage_page(&f, Stage::Discover, &state, &actions, 2_000);
    assert_eq!(
        page.sections[0],
        PageSection::File {
            name: "Skills".into(),
            state: line(
                "Not installed: grilling, tdd. Not checked on desk: it isn't connected",
                CheckTone::Blocker
            ),
            buttons: vec![at],
        }
    );
    let plan = stage_page(
        &f,
        Stage::Plan,
        &state,
        &page_actions(&f, Stage::Plan, ctx),
        2_000,
    );
    assert!(
        !(plan.sections.iter())
            .any(|s| matches!(s, PageSection::File { name, .. } if name == "Skills"))
    );
    // All installed: neither card nor button.
    let none = page_actions(&f, Stage::Discover, RowCtx::default());
    assert!(!none.iter().any(|(_, o)| *o == PanelOutcome::InstallSkills));
    let briefed = feature("s", vec![repo("api", true)], 1);
    let actions = page_actions(&briefed, Stage::Plan, ctx);
    assert!(
        actions
            .iter()
            .any(|(_, o)| *o == PanelOutcome::InstallSkills)
    );
    let plan = stage_page(&briefed, Stage::Plan, &state, &actions, 2_000);
    assert!(matches!(&plan.sections[0], PageSection::File { name, .. } if name == "Skills"));
}

/// A done feature's Ship page offers its retro, then its review once it is
/// written, then only opens it once it became a feature or issues; none
/// while open, or with its project's `retro` off.
/// How far `f`'s retro, written as `text`, is filed.
fn progress(f: &Feature, text: Option<&str>) -> crate::feature::filing::Progress {
    f.retro_filing().progress(&f.retro_origin(), text)
}

#[test]
fn a_done_feature_offers_its_retro_then_its_review() {
    use crate::feature::filing::Progress;
    let mut f = feature("s", vec![repo("api", true)], 0);
    f.status = Status::Done;
    let labels = |f: &Feature, ctx: RowCtx| {
        (page_actions(f, Stage::Ship, ctx).into_iter())
            .filter(|(_, o)| matches!(o, PanelOutcome::StartRetro | PanelOutcome::ReviewRetro))
            .map(|(b, _)| b.label)
            .collect::<Vec<_>>()
    };
    let ctx = RowCtx {
        retro_offered: true,
        ..RowCtx::default()
    };
    assert_eq!(labels(&f, ctx), ["Retro"]);
    let written = RowCtx {
        retro_written: true,
        ..ctx
    };
    assert_eq!(labels(&f, written), ["Review retro", "Retro again"]);
    // While its agent writes it or asks, nothing to start or review.
    use crate::features::retro::RetroAgent;
    for busy in [RetroAgent::Writing, RetroAgent::Asks] {
        let at = |ctx: RowCtx| RowCtx {
            retro_agent: busy,
            ..ctx
        };
        assert!(labels(&f, at(ctx)).is_empty());
        assert!(labels(&f, at(written)).is_empty());
    }
    // Quiet, written or not, it is offered again.
    let quiet = RowCtx {
        retro_agent: RetroAgent::Stopped,
        ..written
    };
    assert_eq!(labels(&f, quiet), ["Review retro", "Retro again"]);
    assert!(labels(&f, RowCtx::default()).is_empty());
    f.retro_into = Some("retro-s".into());
    // Approved, it is only opened again, its tab closed.
    assert_eq!(labels(&f, written), ["Open retro"]);
    assert!(labels(&f, ctx).is_empty());
    assert_ne!(progress(&f, None), Progress::Open);
    assert_eq!(
        crate::features::retro::state(Some(&f)),
        "made into feature retro-s"
    );
    f.retro_into = None;
    // Filed for the team, it is done with too.
    f.retro_filed = vec!["#20".into(), "#21".into()];
    assert_eq!(labels(&f, written), ["Open retro"]);
    assert_ne!(progress(&f, None), Progress::Open);
    assert_eq!(
        crate::features::retro::state(Some(&f)),
        "filed as issues #20, #21"
    );
    // Two proposals, two filed: none is left, so nothing to approve.
    let one = |n: u32| {
        format!(
            "## Proposal {n}: P{n}\n\n### Outcome\n\nx\n\n### In scope\n\n- x\n\n\
             ### Out of scope\n\n- x\n\n### Acceptance criteria\n\n- **C{n}**: Given x, \
             when y, then z.\n\n### Evidence\n\n- e\n"
        )
    };
    let (two, three) = (one(1) + &one(2), one(1) + &one(2) + &one(3));
    assert_eq!(progress(&f, Some(&two)), Progress::All);
    assert_eq!(progress(&f, Some(&three)), Progress::Partly);
    assert_eq!(progress(&f, None), Progress::Partly);
    // Some left to file: its header says Approve files the rest.
    use crate::features::retro::state_as;
    assert_eq!(
        state_as(Some(&f), Some(progress(&f, Some(&two))), false),
        "filed as issues #20, #21"
    );
    assert_eq!(
        state_as(Some(&f), Some(progress(&f, Some(&three))), false),
        "filed as issues #20, #21 so far: Approve files the rest"
    );
    f.retro_filed.clear();
    assert_eq!(progress(&f, Some(&two)), Progress::Open);
    f.status = Status::Open;
    assert!(labels(&f, ctx).is_empty());
}

/// A feature started from an issue links it on every page, as a quiet
/// button that opens it.
#[test]
fn a_feature_from_an_issue_opens_it_from_every_page() {
    let mut f = feature("s", vec![repo("api", true)], 3);
    let url = "https://github.com/o/shop/issues/12";
    let issue_button = |f: &Feature, stage| {
        page_actions(f, stage, RowCtx::default())
            .into_iter()
            .find(|(b, _)| b.label.starts_with("Issue"))
    };
    assert!(issue_button(&f, Stage::Plan).is_none());
    f.issue = Some(feature::IssueRef {
        key: "#12".into(),
        url: url.into(),
        closes: Some("o/shop#12".into()),
    });
    for stage in [Stage::Discover, Stage::Build, Stage::Ship] {
        let (button, outcome) = issue_button(&f, stage).unwrap();
        assert_eq!(button.label, "Issue #12");
        assert_eq!(button.style, ButtonStyle::Quiet);
        assert_eq!(outcome, PanelOutcome::OpenPr(url.into()));
    }
}

/// A client with only the flow view (a web client: no herdr, no brief read
/// of its own) builds the same stage pages as the desktop, the agent's state,
/// the work running and the brief's criteria coming in the mirror.
#[test]
fn a_page_from_the_flow_view_alone_is_the_desktops() {
    use crate::features::page_state::ClientPage;
    use crate::flow::view::View;
    let mut build = feature("b", vec![repo("api", true)], 3);
    build.runs.insert(Stage::Build, agent_run(Some("p1"), None));
    let manual = feature("m", vec![repo("api", true)], 7);
    let criterion = crate::feature::manual::Criterion {
        id: "AC-1".into(),
        title: "Exports".into(),
        text: "Given a list, when exported, then a file comes".into(),
        comment: false,
    };
    let mut web = View::default();
    web.features
        .all
        .insert("acme".into(), vec![build.clone(), manual.clone()]);
    web.mirror.panes.insert(
        "acme".into(),
        crate::features::Panes {
            agents: [("p1".to_owned(), AgentStatus::Working)].into(),
            here: ["p1".to_owned()].into(),
        },
    );
    let key = ("acme".to_owned(), "m".to_owned());
    web.mirror.criteria = vec![(key.clone(), vec![criterion.clone()])];
    let setup = Busy {
        project: "acme".into(),
        slug: "b".into(),
        job: Job::Setup,
        repo: Some("api".into()),
        what: "Setting up".into(),
    };
    web.mirror.busy = vec![(setup, 0)];
    // The desktop reads the brief itself as well.
    let mut desktop = View {
        features: Features {
            all: web.features.all.clone(),
            ..Features::default()
        },
        mirror: web.mirror.clone(),
        ..View::default()
    };
    desktop.features.criteria.insert(key, vec![criterion]);
    let projects = crate::projects::Store::default();
    for (f, stage) in [(&build, Stage::Build), (&manual, Stage::ManualTest)] {
        let page = |view: &View| {
            let ctx = view.row_ctx(&projects, f, 0, false);
            let actions = view.page_buttons(&projects, f, stage, ctx);
            let state = view.panel_state(&projects, f, stage, ClientPage::default(), 2_000);
            stage_page(f, stage, &state, &actions, 2_000)
        };
        assert_eq!(page(&web), page(&desktop), "{stage:?}");
        let actions = page_actions(f, stage, RowCtx::default());
        let bare = stage_page(f, stage, &PanelState::default(), &actions, 2_000);
        assert_ne!(page(&web), bare, "the view's facts show on {stage:?}");
    }
    let state = web.panel_state(
        &projects,
        &build,
        Stage::Build,
        ClientPage::default(),
        2_000,
    );
    assert_eq!(state.agent_status, Some(AgentStatus::Working));
    assert_eq!((state.busy, state.setup), (vec!["api"], Some("Setting up")));
    let state = web.panel_state(
        &projects,
        &manual,
        Stage::ManualTest,
        ClientPage::default(),
        0,
    );
    assert_eq!(state.manual_gate, Some((0, 1)));
    assert_eq!(state.criteria.len(), 1);
}

/// The phone's page and card of a feature come from the flow view alone:
/// what the web server sends with no desktop.
#[test]
fn the_phones_page_and_card_come_from_the_flow_view() {
    use crate::features::page_state::ClientPage;
    use crate::flow::view::View;
    let mut build = feature("b", vec![repo("api", true)], 3);
    build.runs.insert(Stage::Build, agent_run(Some("p1"), None));
    let mut web = View::default();
    web.features.all.insert("acme".into(), vec![build]);
    web.mirror.panes.insert(
        "acme".into(),
        crate::features::Panes {
            agents: [("p1".to_owned(), AgentStatus::Working)].into(),
            here: ["p1".to_owned()].into(),
        },
    );
    let projects = crate::projects::Store::default();
    let page =
        (web.web_page(&projects, "acme", "b", None, ClientPage::default())).expect("Build's page");
    assert_eq!(page.label, "Build");
    assert!(page.own);
    assert_eq!(page.rail.len(), Stage::ALL.len());
    assert_eq!(page.rail[3].mark, NodeMark::Current);
    let agent = (page.sections.iter())
        .find(|s| matches!(s.section, PageSection::Agent { .. }))
        .expect("Build's agent card");
    let dot = match &agent.section {
        PageSection::Agent { dot, .. } => *dot,
        _ => unreachable!(),
    };
    assert_eq!((agent.pane.as_deref(), dot), (Some("p1"), Dot::Working));
    assert_eq!(page.elsewhere, None);
    // Each button carries the feature tab's key pressing it, as the `⋯`
    // menu shows a row's.
    let all = (page.buttons.iter().chain(&page.menu)).chain(
        page.sections
            .iter()
            .flat_map(|s| s.buttons.iter().chain(&s.picks)),
    );
    let keys: Vec<(String, String)> = all
        .filter_map(|b| {
            let chord = crate::keys::web_chord(b.key?)?;
            Some((b.label.clone(), chord["label"].as_str()?.to_owned()))
        })
        .collect();
    assert!(
        keys.contains(&("Restart".into(), "Ctrl+R".into())),
        "{keys:?}"
    );
    // Ctrl+Shift+T is the browser's: no key a page never gets.
    assert!(keys.iter().all(|(_, k)| k != "Ctrl+Shift+T"), "{keys:?}");
    // Another page is asked by its place, and a feature none has, refused.
    let plan = web.web_page(&projects, "acme", "b", Some(1), ClientPage::default());
    assert_eq!(plan.map(|p| p.label), Some("Plan"));
    let none = web.web_page(&projects, "acme", "nope", None, ClientPage::default());
    assert!(none.is_none());
    let card = web.web_card(&projects, "acme", "b").expect("its card");
    assert_eq!(card.marks.len(), Stage::ALL.len());
    assert_eq!(card.big, Some(3));
    assert!(!card.line.is_empty(), "{card:?}");
}

/// Both agent choices show in a browser with the desktop's words, each
/// option sending what the desktop's does.
#[test]
fn a_browser_s_agent_choices_are_the_desktop_s() {
    use crate::features::page_state::ClientPage;
    use chrome::ChoiceOf;
    let mut f = feature("b", vec![repo("api", true)], 3);
    f.runs.insert(Stage::Build, agent_run(Some("p1"), None));
    let mut review = feature("r", vec![repo("api", true)], 5);
    review
        .runs
        .insert(Stage::Build, agent_run(Some("p2"), None));
    let mut web = crate::flow::view::View::default();
    web.features
        .all
        .insert("acme".into(), vec![f.clone(), review.clone()]);
    let projects = crate::projects::Store::default();
    for (f, choice) in [(&f, ChoiceOf::Milestones), (&review, ChoiceOf::Fixes)] {
        let page = (web.web_page(&projects, "acme", &f.slug, None, ClientPage::default())).unwrap();
        let shown = (page.sections.iter())
            .find(|s| matches!(s.section, PageSection::AgentChoice { of, .. } if of == choice))
            .unwrap_or_else(|| panic!("{choice:?} on its page"));
        let labels: Vec<&str> = shown.buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels, choice.labels());
        for (i, button) in shown.buttons.iter().enumerate() {
            let hit = FeatureTabHit::AgentChoice(choice, i);
            let mut panel = FeaturePanel::default();
            let (outcome, _) = panel.click(hit, f, Default::default());
            assert_eq!(outcome.map(|o| format!("{o:?}")), Some(button.id()));
        }
    }
}

/// A research agent at work has Stop on its card in a browser, which can't
/// close its tab: asked first, then the daemon's command. An answered one
/// links its answer.
#[test]
fn a_browser_stops_research_and_reads_its_answer() {
    use crate::feature::agents::ResearchRun;
    use crate::features::Press;
    use crate::features::page_state::ClientPage;
    use crate::flow::{Act, view::View};
    let mut f = feature("b", vec![repo("api", true)], 0);
    let run = |id, pane: Option<&str>, done| ResearchRun {
        id,
        question: format!("Which {id}?"),
        why: Some("It picks the store".into()),
        agent: "claude".into(),
        pane: pane.map(Into::into),
        started: Some(1),
        done,
        ..ResearchRun::default()
    };
    f.research = vec![run(1, Some("p7"), None), run(2, None, Some(2))];
    let mut web = View::default();
    web.features.all.insert("acme".into(), vec![f]);
    let projects = crate::projects::Store::default();
    let page = (web.web_page(&projects, "acme", "b", Some(0), ClientPage::default()))
        .expect("Discover's page");
    let card = |name: &str| {
        (page.sections.iter())
            .find(|s| matches!(&s.section, PageSection::Agent { name: n, .. } if n == name))
            .unwrap_or_else(|| panic!("{name} on Discover's page"))
    };
    let running = card("Research R1");
    assert_eq!(running.why.as_deref(), Some("It picks the store"));
    let stop = (running.buttons.iter())
        .find(|b| b.label == "Stop")
        .expect("Stop on Research R1");
    assert_eq!(stop.id(), "StopResearch(1)");
    assert_eq!(
        card("Research R2").answer.as_deref(),
        Some("research-R2.md")
    );
    match web.web_press(&projects, "acme", "b", &PanelOutcome::StopResearch(1), "") {
        Press::Ask { go, acts, .. } => {
            assert_eq!(
                (go.as_str(), acts),
                ("Stop", vec![Act::StopResearch { id: 1 }])
            );
        }
        other => panic!("{other:?}"),
    }
}

/// A press on the phone's page goes to the flow daemon as the command a
/// desktop sends for it, with no desktop: what a desktop asks first is
/// asked on the page, what it reads is read from the view.
#[test]
fn a_phone_press_is_the_command_a_desktop_sends() {
    use crate::agents::{cli::CliAgent, icons::AgentIcon};
    use crate::features::Press;
    use crate::features::stages::{
        agents::PickKind, manual_test::Outcome as Manual, plan_review::PlanChange,
        review::ReviewChange, review_cards::ItemAct,
    };
    use crate::flow::{Act, view::View};
    let mut web = View::default();
    let cli = |name: &str, command: &str| CliAgent {
        name: name.into(),
        command: command.into(),
        icon: AgentIcon::Claude,
    };
    web.cli_agents = vec![cli("Claude Code", "claude"), cli("Grok", "grok")];
    web.features.all.insert(
        "acme".into(),
        vec![feature("b", vec![repo("api", true)], 3)],
    );
    let projects = crate::projects::Store::default();
    let write = |web: &View, outcome: PanelOutcome, text: &str| {
        web.web_press(&projects, "acme", "b", &outcome, text)
    };
    let press = |web: &View, outcome: PanelOutcome| write(web, outcome, "");
    assert_eq!(
        press(&web, PanelOutcome::RerunCheck(2)),
        Press::Acts(vec![Act::RerunCheck { index: 2 }])
    );
    assert_eq!(
        press(&web, PanelOutcome::AddRepository),
        Press::Refused(feature::layout::NO_REPOSITORY.into())
    );
    assert_eq!(
        press(&web, PanelOutcome::StartAgent(Stage::Build, false)),
        Press::Acts(vec![Act::Start {
            stage: Stage::Build,
            fresh: false
        }])
    );
    // A fresh agent with none at work asks nothing.
    assert_eq!(
        press(&web, PanelOutcome::StartAgent(Stage::Build, true)),
        Press::Acts(vec![Act::Start {
            stage: Stage::Build,
            fresh: true
        }])
    );
    assert_eq!(
        press(&web, PanelOutcome::NotYet(Stage::Plan)),
        Press::Refused("Mark Plan done first".into())
    );
    assert_eq!(
        press(&web, PanelOutcome::SendFixes),
        Press::Acts(vec![Act::FindingsGo { unplanned: false, fresh: None }])
    );
    // Picks: the agent's chip, its effort typed; the one it runs anyway is
    // no pick, one it can't run refused.
    assert_eq!(
        press(&web, PanelOutcome::PickAgent(Stage::Build, "Grok".into())),
        Press::Acts(vec![Act::PickAgent {
            stage: Stage::Build,
            name: Some("Grok".into())
        }])
    );
    assert!(matches!(
        press(
            &web,
            PanelOutcome::PickAgent(Stage::Build, "Claude Code".into())
        ),
        Press::Refused(_)
    ));
    assert_eq!(
        write(&web, PanelOutcome::PickEffort(Stage::Build), "HIGH"),
        Press::Acts(vec![Act::StagePick {
            stage: Stage::Build,
            agent: "Claude Code".into(),
            kind: PickKind::Effort,
            value: Some("high".into()),
        }])
    );
    assert!(matches!(
        write(&web, PanelOutcome::PickEffort(Stage::Build), "loud"),
        Press::Refused(why) if why.starts_with("Claude Code takes none of that")
    ));
    assert_eq!(
        press(&web, PanelOutcome::RunChecks),
        Press::Acts(vec![Act::RunVerify])
    );
    // Start over and other confirms of the desk's are asked on the page.
    assert!(matches!(
        press(&web, PanelOutcome::StartOver(Stage::Build)),
        Press::Ask { title, acts, .. }
            if title == "Start Build over?" && acts == [Act::StartOver { stage: Stage::Build }]
    ));
    // A finding's mark, and one asking why: what comes of it after.
    let decided = |decision: Decision, done: &str| {
        Press::Acts(vec![
            Act::Review {
                change: ReviewChange::Decide {
                    id: "r1-1".into(),
                    decision,
                },
            },
            Act::AfterDecision {
                done: done.into(),
                undo: None,
            },
        ])
    };
    assert_eq!(
        press(
            &web,
            PanelOutcome::DecideFinding("r1-1".into(), Decision::Fix)
        ),
        decided(Decision::Fix, "Finding r1-1 marked to fix")
    );
    assert_eq!(
        write(&web, PanelOutcome::AskDismiss("r1-1".into()), "by design"),
        decided(
            Decision::Dismiss("by design".into()),
            "Finding r1-1 dismissed"
        )
    );
    // Text asked for goes in its command: a comment on the stage it is at.
    assert_eq!(
        write(&web, PanelOutcome::AddComment, "rename it"),
        Press::Acts(vec![Act::Review {
            change: ReviewChange::Add {
                text: "rename it".into()
            }
        }])
    );
    assert_eq!(
        press(&web, PanelOutcome::Manual(Manual::MarkPassed)),
        Press::Acts(vec![Act::ManualPassed])
    );
    assert_eq!(
        press(&web, PanelOutcome::AcceptAllSuggestions),
        Press::Acts(vec![Act::PlanReview {
            change: PlanChange::AcceptAll
        }])
    );
    // A suggestion none has is refused, not sent.
    assert!(matches!(
        press(
            &web,
            PanelOutcome::OnSuggestion("s1-1".into(), ItemAct::DeleteOwn)
        ),
        Press::Refused(_)
    ));
    web.mirror.verifying.push(("acme".into(), "b".into()));
    assert!(matches!(
        press(&web, PanelOutcome::RunChecks),
        Press::Refused(_)
    ));
    assert!(matches!(
        web.web_press(&projects, "acme", "nope", &PanelOutcome::RunFailed, ""),
        Press::Refused(_)
    ));
    // Sent back, the file waiting for review goes with what was written.
    assert!(web.web_send_back("acme", "b", "more").is_err());
    let f = web.features.all.get_mut("acme").unwrap();
    f[0] = feature("b", vec![repo("api", true)], 1);
    f[0].runs
        .insert(Stage::Plan, crate::feature::agents::StageRun::default());
    f[0].runs.get_mut(&Stage::Plan).unwrap().phase = crate::feature::run::Phase::Gate { at: 1 };
    assert_eq!(
        web.web_send_back("acme", "b", " shorter "),
        Ok(vec![
            Act::SendBack {
                stage: Stage::Plan,
                comments: "shorter".into()
            },
            Act::SentBackComments {
                stage: Stage::Plan,
                sent: Vec::new()
            },
        ])
    );
    assert_eq!(
        web.web_send_back("acme", "b", " "),
        Err("Say what should change".into())
    );
    // Every outcome sent as one command alike is one, on any client.
    for outcome in [
        PanelOutcome::SetUp,
        PanelOutcome::SendPrompt(Stage::Plan),
        PanelOutcome::ResumeAgent(Stage::Plan),
        PanelOutcome::Continue(Stage::Build),
        PanelOutcome::RunFailed,
        PanelOutcome::StopCheck(0),
        PanelOutcome::StopChecks,
        PanelOutcome::PlanFixes,
        PanelOutcome::MakeVerifyFixes,
        PanelOutcome::AskFixPlan,
        PanelOutcome::AskReviewer,
        PanelOutcome::WriteFinalPlan,
        PanelOutcome::UpdatePrHead,
        PanelOutcome::WriteSummary,
        PanelOutcome::PullBase("api".into()),
        PanelOutcome::ResolveConflicts("api".into(), true),
        PanelOutcome::ResolveAllConflicts(false),
        PanelOutcome::FreshMilestones(true),
        PanelOutcome::FreshFixes(false),
        PanelOutcome::Touch("api".into()),
        PanelOutcome::FixCi("api".into(), true),
        PanelOutcome::RerunShipCi("api".into()),
    ] {
        assert!(outcome.plain_act().is_some(), "{outcome:?}");
    }
    assert_eq!(PanelOutcome::ShowAgent(Stage::Build).plain_act(), None);
    // A fix round's agent picked on a toast starts it again by a command,
    // Code review's too: the daemon holds its comments (ADR 0020).
    use crate::features::stages::fix::FixStart;
    assert_eq!(
        FixStart::ManualTest { unplanned: true }.act(None),
        crate::flow::Act::ManualFixesGo { unplanned: true, fresh: None }
    );
    assert_eq!(
        FixStart::CodeReview { unplanned: false }.act(Some(true)),
        crate::flow::Act::CodeReviewFixes { unplanned: false, fresh: Some(true) }
    );
}

#[test]
fn the_web_says_what_the_desktop_says_after_a_suggestion_is_decided() {
    use crate::feature::plan_review::{self, PlanReview, State};
    use crate::flow::{Act, button::Button, view::View};
    let mut f = feature("p", vec![repo("api", true)], stage_index(Stage::PlanReview));
    let mut review = PlanReview::default();
    let raws = plan_review::parse(
        r#"{"suggestions": [{"kind": "question", "plan": "M1", "title": "A?", "why": "w"},
            {"kind": "question", "plan": "M2", "title": "B?", "why": "w"}]}"#,
    )
    .unwrap();
    let ids = plan_review::import(&mut review, 1, raws).ids;
    f.plan_review = Some(review);
    let mut web = View::default();
    web.features.all.insert("acme".into(), vec![f]);
    let set = |web: &mut View, i: usize, state: State| {
        let f = &mut web.features.all.get_mut("acme").unwrap()[0];
        let review = f.plan_review.as_mut().unwrap();
        let s = review
            .suggestions
            .iter_mut()
            .find(|s| s.id == ids[i])
            .unwrap();
        s.state = state;
    };
    let before = web.suggestion_states("acme", "p");
    assert_eq!(web.suggestions_said("acme", "p", &before), None);
    // One decided while another is open: its words, and Undo.
    set(&mut web, 0, State::Accepted);
    let (text, button) = web.suggestions_said("acme", "p", &before).unwrap();
    assert_eq!(text, format!("Suggestion {} accepted", ids[0]));
    assert!(
        matches!(&button, Some((label, Button::Act { act: Act::PlanReview { .. }, .. })) if label == "Undo")
    );
    // The last decided: what comes next.
    let before = web.suggestion_states("acme", "p");
    set(&mut web, 1, State::Rejected);
    let (text, button) = web.suggestions_said("acme", "p", &before).unwrap();
    assert_eq!(text, "All suggestions decided: 1 accepted");
    assert!(
        matches!(&button, Some((label, Button::Act { act: Act::WriteFinalPlan, .. })) if label == "Write final plan")
    );
    // Reopened: said so, nothing to undo.
    let before = web.suggestion_states("acme", "p");
    set(&mut web, 1, State::Open);
    let (text, button) = web.suggestions_said("acme", "p", &before).unwrap();
    assert_eq!(text, format!("Suggestion {} reopened", ids[1]));
    assert!(button.is_none());
}

/// A brief waiting for review has its review tab's actions on its web page,
/// in the tab's words: Approve asks what the stage page's Approve asks, and
/// a file not waiting takes none.
#[test]
fn a_file_waiting_for_review_has_its_tabs_actions_on_the_web() {
    use crate::features::Press;
    use crate::flow::view::View;
    let mut f = feature("b", vec![repo("api", true)], 0);
    f.runs.insert(Stage::Discover, agent_run(None, Some(1_500)));
    let mut web = View::default();
    web.features.all.insert("acme".into(), vec![f]);
    let projects = crate::projects::Store::default();
    let brief = crate::feature::artifacts::name(Stage::Discover).expect("brief");
    let review = web
        .web_doc_review("acme", "b", brief)
        .expect("it takes comments");
    assert_eq!((review.own, review.comments.len()), (0, 0));
    assert_eq!(review.clear_ask, "Delete the review's 0 comments for good?");
    let approve = web.web_doc_approve(&projects, "acme", "b", brief);
    let page = web.web_press(
        &projects,
        "acme",
        "b",
        &PanelOutcome::ApproveDoc(Stage::Discover),
        "",
    );
    assert_eq!(approve, page);
    assert!(web.web_doc_review("acme", "b", "plan.md").is_none());
    assert!(matches!(
        web.web_doc_approve(&projects, "acme", "b", "plan.md"),
        Press::Refused(_)
    ));
}

/// A comment on the change as a whole, written on Code review's page in a
/// browser, is the daemon's command, as one in the diff is: no desktop.
#[test]
fn a_code_review_comment_from_a_browser_is_a_command() {
    use crate::features::Press;
    use crate::features::stages::doc_review::DocCommentChange;
    use crate::flow::{Act, view::View};
    let at = Stage::ALL
        .iter()
        .position(|s| *s == Stage::CodeReview)
        .expect("stage");
    let f = feature("b", vec![repo("api", true)], at);
    let root = f.touched().next().expect("touched").worktree.clone();
    let mut web = View::default();
    web.features.all.insert("acme".into(), vec![f]);
    let projects = crate::projects::Store::default();
    match web.web_press(
        &projects,
        "acme",
        "b",
        &PanelOutcome::AddComment,
        " Split it ",
    ) {
        Press::Acts(acts) => match &acts[..] {
            [
                Act::CodeComment {
                    change: DocCommentChange::Insert { comment },
                },
            ] => {
                assert_eq!((&comment.root, comment.text.as_str()), (&root, "Split it"));
                assert!(comment.path.is_empty() && comment.lines.is_empty());
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    // One on lines of the diff, as the page sends it.
    let args = serde_json::json!({
        "op": "add", "repo": "api", "path": "src/a.rs", "text": "Name it",
        "lines": [{ "kind": "added", "number": 3, "text": "let x = 1;" }],
    });
    match web.web_code_comment("acme", "b", &args) {
        Ok(Act::CodeComment {
            change: DocCommentChange::Insert { comment },
        }) => {
            assert_eq!(
                (comment.path.as_str(), comment.lines.len()),
                ("src/a.rs", 1)
            );
            assert_eq!(comment.lines[0].kind, crate::git::diff::LineKind::Added);
        }
        other => panic!("{other:?}"),
    }
    let elsewhere = serde_json::json!({ "op": "add", "repo": "web", "text": "x" });
    assert!(web.web_code_comment("acme", "b", &elsewhere).is_err());
}

/// A web view at Ship, as the flow daemon's view has it: feature `f` and
/// its latest probe finding `check`.
fn web_at_ship(f: Feature, check: Option<ShipCheck>) -> crate::flow::view::View {
    let mut web = crate::flow::view::View::default();
    let key = (f.project.clone(), f.slug.clone());
    web.features.all.insert(f.project.clone(), vec![f]);
    web.features.took_probe(&key, probe(check));
    web
}

/// Ship from a browser asks with the desktop's Ship sheet: its steps, the
/// squash's message as `squash_message` starts it, then sends the command a
/// desktop's sheet sends, the message as edited.
#[test]
fn a_browsers_ship_sheet_sends_what_the_desktops_does() {
    use crate::features::{Press, shipping::run::ShipRun};
    use crate::flow::Act;
    let mut f = feature("s", vec![repo("api", true)], 8);
    f.project = "acme".into();
    f.title = "Dark mode".into();
    let mut c = check(&[], &["api"], &[]);
    if let Some(c) = c.as_mut() {
        c.repos[0].route = Route::Merge;
    }
    let web = web_at_ship(f.clone(), c);
    let projects = crate::projects::Store::default();
    let (title, body, message, asked) =
        match web.web_press(&projects, "acme", "s", &PanelOutcome::Ship, "") {
            Press::Ship {
                title,
                body,
                message,
                asked,
                first,
            } => {
                assert!(first.is_empty());
                (title, body, message, asked)
            }
            other => panic!("{other:?}"),
        };
    assert_eq!(title, "Ship \u{201c}Dark mode\u{201d}?");
    assert!(!body.is_empty());
    assert_eq!(message.as_deref(), Some(ship::squash_message(&f).as_str()));
    assert!(
        (asked.actions.iter()).any(|a| matches!(a, Action::Squash { .. })),
        "{asked:?}"
    );
    // Sent with the message as edited, the sheet's own steps.
    let went = web.web_ship_go(&projects, "acme", "s", &asked, " Dark mode\n\nEdited ");
    let want = Act::ShipRun {
        run: Box::new(ShipRun::Ship {
            asked: asked.clone(),
            message: "Dark mode\n\nEdited".into(),
        }),
    };
    assert_eq!(went, Ok(want));
    assert!(
        web.web_ship_go(&projects, "acme", "s", &asked, "  ")
            .is_err()
    );
    // What Ship does changed since the sheet asked: refused.
    let other = Asked {
        actions: Vec::new(),
        patch: None,
    };
    assert!(
        web.web_ship_go(&projects, "acme", "s", &other, "x")
            .is_err()
    );
    // A page's Ship and Push base are the browser's to press.
    let push_base = PanelOutcome::PushBase("api".into());
    assert_ne!(
        push_base.facts().phone,
        crate::features::outcome_facts::Phone::Hidden
    );
}

/// Push base ticks the step, then asks with the Ship sheet as it ships once
/// ticked; Reopen is the daemon's command; the Ship page's tick boxes and
/// ways press as their rows do.
#[test]
fn a_browser_pushes_a_merged_base_and_ticks_ships_rows() {
    use crate::features::{Press, shipping::change::ShipChange};
    use crate::flow::Act;
    let mut f = feature("s", vec![repo("api", true)], 8);
    f.project = "acme".into();
    // Squashed into its base here, the base not pushed.
    f.ship_ran(crate::feature::ShipDone {
        at: 1_900,
        repo: "api".into(),
        step: ShipStep::Merge,
        sha: Some("3f9c2a1".into()),
        url: None,
        undone: None,
    });
    f.ship_plan
        .repos
        .insert("api".into(), crate::feature::RepoPlan::new(Route::Merge));
    let mut c = check(&[], &["api"], &[]);
    if let Some(c) = c.as_mut() {
        c.repos[0].route = Route::Merge;
        c.repos[0].merged = true;
        c.repos[0].unpushed = Some(1);
    }
    let web = web_at_ship(f, c);
    let projects = crate::projects::Store::default();
    let push = PanelOutcome::PushBase("api".into());
    match web.web_press(&projects, "acme", "s", &push, "") {
        Press::Ship { asked, first, .. } => {
            let tick = Act::Ship {
                change: Box::new(ShipChange::Step {
                    repo: "api".into(),
                    step: ShipStep::PushBase,
                }),
            };
            assert_eq!(first, vec![tick]);
            assert!(
                (asked.actions.iter()).any(|a| matches!(a, Action::PushBase { .. })),
                "{asked:?}"
            );
        }
        other => panic!("{other:?}"),
    }
    let route = PanelOutcome::ShipRoute("api".into(), Route::Nothing);
    assert_eq!(
        web.web_press(&projects, "acme", "s", &route, ""),
        Press::Acts(vec![Act::Ship {
            change: Box::new(ShipChange::Route {
                repo: "api".into(),
                route: Route::Nothing,
            }),
        }])
    );
    // Reopened as the daemon's command, locked as a desktop finds it.
    let reopen = PanelOutcome::Untick(Stage::ManualTest);
    assert!(matches!(
        web.web_press(&projects, "acme", "s", &reopen, ""),
        Press::Refused(why) if why.contains("locked")
    ));
    let mut fresh = feature("t", vec![repo("api", true)], 8);
    fresh.project = "acme".into();
    let web = web_at_ship(fresh, check(&[], &["api"], &[]));
    assert_eq!(
        web.web_press(&projects, "acme", "t", &reopen, ""),
        Press::Acts(vec![Act::Reopen {
            stage: Stage::ManualTest
        }])
    );
}

/// A sandbox's log is read for a browser only from its own folder, and its
/// app's pages are links on the Manual test page; Stop asks as the desktop.
#[test]
fn a_browser_reads_a_sandbox_log_from_its_folder_and_gets_its_pages() {
    use crate::feature::sandbox_run::{FailedStep, prepare_log};
    use crate::features::{Press, stages::gerdr_sandbox::sandbox_dir};
    use crate::flow::view::View;
    let at = Stage::ALL
        .iter()
        .position(|s| *s == Stage::ManualTest)
        .expect("stage");
    let mut f = feature("m", vec![repo("api", true)], at);
    f.project = "acme".into();
    let step = |log: PathBuf| {
        Some(Box::new(FailedStep {
            shown: "npm ci".into(),
            line: "npm ci".into(),
            dir: "/w".into(),
            excerpt: Vec::new(),
            log,
        }))
    };
    let view = |f: &Feature| {
        let mut web = View::default();
        web.features.all.insert("acme".into(), vec![f.clone()]);
        web
    };
    assert!(view(&f).web_sandbox_log("acme", "m").is_err());
    let own = prepare_log(&sandbox_dir("acme", "m"));
    f.sandbox = Some(feature::sandbox_run::SandboxRun {
        failed: Some("npm ci failed".into()),
        failed_step: step("/etc/passwd".into()),
        ..Default::default()
    });
    assert!(view(&f).web_sandbox_log("acme", "m").is_err());
    if let Some(run) = f.sandbox.as_mut() {
        run.failed_step = step(own.clone());
    }
    assert_eq!(
        view(&f).web_sandbox_log("acme", "m"),
        Ok((own, "npm ci".to_owned()))
    );
    // Running, its pages show as links.
    let mut run = super::shipping::running_run();
    run.pages = vec![feature::sandbox_pages::Page {
        name: "App".into(),
        url: "https://app.test/".into(),
        guess: false,
    }];
    f.sandbox = Some(run);
    let projects = crate::projects::Store::default();
    let web = view(&f);
    let page = web.web_page(
        &projects,
        "acme",
        "m",
        Some(at),
        crate::features::page_state::ClientPage::default(),
    );
    let sandbox = page.and_then(|p| p.sandbox).expect("its sandbox");
    assert_eq!(
        sandbox.pages,
        [("Open app".to_owned(), "https://app.test/".to_owned())]
    );
    match web.web_press(&projects, "acme", "m", &PanelOutcome::StopSandbox, "") {
        Press::Ask { go, .. } => assert_eq!(go, "Stop"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_full_agent_s_ask_has_its_keys_on_the_page() {
    let mut f = feature("g", vec![repo("api", true)], Stage::ManualTest as usize);
    let mut round = manual_round(3, None, None);
    round.group_asked(crate::feature::fix_round::GroupAsk {
        group: 1,
        context: crate::ai_work::context::Context {
            used: 140_000,
            window: None,
        },
        at: 1_300,
        keep: false,
        held: false,
    });
    f.fix_round = Some(round);
    let slugs = vec![f.slug.clone()];
    let mut panel = FeaturePanel {
        slug: f.slug.clone(),
        ..FeaturePanel::default()
    };
    // Ctrl+Shift+Enter reopens a done stage elsewhere: here it keeps the agent.
    for (shift, fresh) in [(false, true), (true, false)] {
        let mods = ModifiersState {
            ctrl: true,
            shift,
            ..ModifiersState::default()
        };
        let pressed = panel.key(
            &mods,
            Keysym::Return,
            &f,
            &slugs,
            RowCtx::default(),
            &[],
            &[],
            &[],
        );
        assert_eq!(pressed, Some(PanelOutcome::FixGroup { fresh }));
    }
    let hints = tab_view(&panel, &f, &slugs, &PanelState::default(), 2_000).hints;
    for key in ["Ctrl+Enter", "Ctrl+Shift+Enter"] {
        assert!(hints.iter().any(|(k, _)| k == key), "{hints:?}");
    }
    // The sidebar says it is the user's turn: Build's dot and the card.
    let state = LineState::from(&PanelState::default());
    let mark = node_mark(&f, Stage::Build, RowCtx::default(), &state);
    assert_eq!(mark, NodeMark::Waiting);
    let (_, line, tone) = card_status(&f, &state, CardHold::default(), None, 0);
    assert_eq!(tone, chrome::CardTone::Waits, "{line}");
}

/// A file gerdr didn't take leaves the user's turn: the card, the file and
/// the feature's line say why, not only "your turn" (desktop and web).
#[test]
fn a_file_not_taken_says_why_on_its_page_and_card() {
    use crate::features::page_state::ClientPage;
    use crate::flow::view::View;
    let mut f = feature("b", vec![repo("api", true)], 1);
    f.runs.insert(Stage::Plan, agent_run(Some("p1"), None));
    let mut web = View::default();
    web.features.all.insert("acme".into(), vec![f]);
    web.mirror.panes.insert(
        "acme".into(),
        crate::features::Panes {
            agents: [("p1".to_owned(), AgentStatus::Idle)].into(),
            here: ["p1".to_owned()].into(),
        },
    );
    let why = "the agent changed the code in api (src/x.rs)";
    web.mirror.agents.push((
        ("acme".into(), "b".into(), Stage::Plan),
        crate::features::stages::agents::WatchView {
            refused: Some(why.into()),
            ..Default::default()
        },
    ));
    let projects = crate::projects::Store::default();
    let page = web.web_page(&projects, "acme", "b", None, ClientPage::default()).unwrap();
    let file = (page.sections.iter())
        .find_map(|s| match &s.section {
            PageSection::File { state, .. } => Some(state.clone()),
            _ => None,
        })
        .expect("plan.md's card");
    assert_eq!(file, CheckLine { text: format!("not taken: {why}"), tone: CheckTone::Blocker });
    let card = web.web_card(&projects, "acme", "b").unwrap();
    assert_eq!(card.line, format!("Plan \u{b7} not taken: {why}"));
    assert_eq!(card.tone, chrome::CardTone::Waits);
}
