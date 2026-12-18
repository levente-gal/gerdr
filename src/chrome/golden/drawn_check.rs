//! What the pointer is shown it can press is what a press takes (ADR
//! 0007), checked on the golden views: each debug outline (`hit_rects`)
//! takes a press at its centre, and each spot the pointer is a hand over
//! is outlined.

use super::super::*;
use super::*;
use crate::geometry::{Point, Size};

/// The output the surfaces are laid out on.
fn output() -> Size<i32, Logical> {
    (1600, 1000).into()
}

/// A surface laid out from one golden view: its name, what the frame
/// drew for it, whether a press takes `pos`, and whether the pointer is a
/// hand there (as its popup's `control_at` says).
struct Case {
    name: String,
    drawn: Drawn,
    takes: Box<dyn Fn(Point<f64, Logical>) -> bool>,
    hand: Box<dyn Fn(Point<f64, Logical>) -> bool>,
}

fn case(
    name: impl Into<String>,
    drawn: Drawn,
    takes: impl Fn(Point<f64, Logical>) -> bool + 'static,
    hand: impl Fn(Point<f64, Logical>) -> bool + 'static,
) -> Case {
    Case {
        name: name.into(),
        drawn,
        takes: Box::new(takes),
        hand: Box::new(hand),
    }
}

/// Whether `pos` is on one of `rects`.
fn on(rects: &[Rect], pos: Point<f64, Logical>) -> bool {
    rects.iter().any(|r| r.to_f64().contains(pos))
}

fn cases() -> Vec<Case> {
    let size = output();
    let mut out = Vec::new();

    let v = quit();
    let layout = quit_layout(size, v.rows.len(), v.switch_to.is_some());
    let rects: Vec<Rect> = layout.rows.iter().chain(&layout.buttons).copied().collect();
    let (a, b) = (rects.clone(), rects);
    out.push(case(
        "quit",
        Drawn {
            quit: Some(layout),
            ..Drawn::default()
        },
        move |p| on(&a, p),
        move |p| on(&b, p),
    ));

    for sandbox in [false, true] {
        let v = restart(sandbox);
        let layout = restart_layout(size, v.rows.len(), v.action);
        let rects: Vec<Rect> = layout.rows.iter().chain(&layout.buttons).copied().collect();
        let (a, b) = (rects.clone(), rects);
        out.push(case(
            format!("restart {sandbox}"),
            Drawn {
                restart: Some(layout),
                ..Drawn::default()
            },
            move |p| on(&a, p),
            move |p| on(&b, p),
        ));
    }

    for error in [false, true] {
        let layout = identity_layout(size, identity(error).error.is_some());
        let (a, b) = (layout.clone(), layout.controls());
        out.push(case(
            format!("identity {error}"),
            Drawn {
                identity: Some(layout),
                ..Drawn::default()
            },
            move |p| a.hit(p).is_some(),
            move |p| on(&b, p),
        ));
    }

    for (name, v) in crate::projects::home_setup::form::tests::pages() {
        let layout = home_setup_layout(&v, size);
        let (a, b) = (layout.clone(), layout.controls());
        out.push(case(
            name,
            Drawn {
                home_setup: Some(layout),
                ..Drawn::default()
            },
            move |p| a.hit(p).is_some(),
            move |p| on(&b, p),
        ));
    }

    let dialogs = [
        ("finding", finding_dialog(false)),
        ("finding error", finding_dialog(true)),
        ("comment shot", comment_dialog_shot()),
        ("comment pick", comment_dialog_pick()),
        ("reject", finding_dialog_reject()),
        ("squash", ship_squash_dialog()),
    ];
    for (name, v) in dialogs {
        let layout = finding_dialog_layout(&v, size);
        let (a, b) = (layout.clone(), layout.controls());
        out.push(case(
            name,
            Drawn {
                finding_dialog: Some(layout),
                ..Drawn::default()
            },
            move |p| a.hit(p).is_some(),
            move |p| on(&b, p),
        ));
    }

    for n in 0..4 {
        let layout = machine_layout(&machine(n), size);
        let (a, b) = (layout.clone(), layout.buttons.clone());
        out.push(case(
            format!("machine {n}"),
            Drawn {
                machine: Some(layout),
                ..Drawn::default()
            },
            move |p| a.hit(p).is_some(),
            move |p| on(&b, p),
        ));
    }

    let features = [
        ("new feature", new_feature()),
        ("new feature bases", new_feature_bases()),
        ("new review", new_review()),
        ("new review pulls", new_review_pulls()),
    ];
    for (name, v) in features {
        let layout = new_feature_layout(size, v.slots, v.error.is_some(), &v.reviewers);
        let (a, b, top) = (layout.clone(), layout.controls(), v.top);
        out.push(case(
            name,
            Drawn {
                new_feature: Some(layout),
                ..Drawn::default()
            },
            move |p| a.hit(top, p).is_some(),
            move |p| on(&b, p),
        ));
    }

    for (name, v) in [("menu", menu()), ("full menu", full_menu())] {
        let layout = menu_layout(v.anchor, &v.rows, size);
        let items = layout.1.clone();
        let (a, b) = (items.clone(), items);
        out.push(case(
            name,
            Drawn {
                menu: Some(layout),
                ..Drawn::default()
            },
            move |p| on(&a, p),
            move |p| on(&b, p),
        ));
    }

    for (name, v) in [("tasks", status_panel()), ("phones", phones_panel())] {
        let layout = tasks_layout(&v, size, 40);
        let (a, b) = (layout.clone(), layout.controls());
        out.push(case(
            name,
            Drawn {
                tasks: Some(layout),
                ..Drawn::default()
            },
            move |p| a.hit(p).is_some(),
            move |p| on(&b, p),
        ));
    }

    for n in 0..4 {
        let layout = machines_layout(&machines_case(n), size);
        let (a, b) = (layout.clone(), layout.controls());
        out.push(case(
            format!("machines {n}"),
            Drawn {
                machines: Some(layout),
                ..Drawn::default()
            },
            move |p| a.hit(p).is_some(),
            move |p| on(&b, p),
        ));
    }

    let v = inbox();
    let layout = inbox_layout(&v, size);
    let (a, av) = (layout.clone(), v.clone());
    let (b, bv) = (layout.clone(), v);
    out.push(case(
        "inbox",
        Drawn {
            inbox: Some(layout),
            ..Drawn::default()
        },
        move |p| inbox_hit(&av, &a, p).is_some_and(|hit| hit != InboxHit::Panel),
        move |p| {
            !matches!(
                inbox_hit(&bv, &b, p),
                None | Some(InboxHit::Panel | InboxHit::Query)
            )
        },
    ));

    let v = status_footer();
    let layout = footer_layout(&v, (size.w, 40).into());
    let a = layout.clone();
    let up = move |p: Point<f64, Logical>| {
        a.hit(Point::from((p.x, p.y - (size.h - 40) as f64)))
            .is_some()
    };
    out.push(case(
        "footer",
        Drawn {
            footer: Some(layout),
            ..Drawn::default()
        },
        up.clone(),
        up,
    ));

    for (name, agents) in [("sidebar", agents()), ("sidebar many", many_agents())] {
        let layout = sidebar_layout(&workspaces(), &agents, 300);
        let a = layout.clone();
        let hit = move |p: Point<f64, Logical>| p.x < 300.0 && a.hit(p).is_some();
        out.push(case(
            name,
            Drawn {
                sidebar: Some(layout),
                ..Drawn::default()
            },
            hit.clone(),
            hit,
        ));
    }

    for (name, v) in [
        ("strip", strip_view()),
        ("pinned strip", pinned_strip_view()),
    ] {
        let strip = TabStripDrawn::of(&v, Rect::new((300, 0).into(), (1300, 36).into()));
        let a = strip.clone();
        let hit = move |p: Point<f64, Logical>| a.hit(p).is_some();
        out.push(case(
            name,
            Drawn {
                tab_strip: Some(strip),
                ..Drawn::default()
            },
            hit.clone(),
            hit,
        ));
    }

    let bars = [
        ("pane bar", pane_bar()),
        ("pane bar web", pane_bar_web()),
        ("pane bar waiting", pane_bar_waiting()),
        ("pane bar unfocused", pane_bar_unfocused()),
    ];
    for (name, v) in bars {
        let bar = PaneBarDrawn::of(&v);
        let a = bar.clone();
        let (b, bv) = (bar.clone(), v.clone());
        out.push(case(
            name,
            Drawn {
                pane_bars: vec![bar],
                ..Drawn::default()
            },
            move |p| a.bar.to_f64().contains(p),
            move |p| matches!(b.hit(p), Some(BarHit::Button(_))) && bv.rect.to_f64().contains(p),
        ));
    }

    let layout = switcher_geometry(&switcher(), Rect::new((0, 0).into(), size));
    let rects: Vec<Rect> = layout.rows.iter().chain(&layout.chips).copied().collect();
    let list = layout.list;
    let (a, b) = (rects.clone(), rects);
    out.push(case(
        "switcher",
        Drawn {
            switcher: Some(layout),
            ..Drawn::default()
        },
        move |p| on(&a, p),
        move |p| on(&b, p) && list.to_f64().contains(p),
    ));

    let panel = Rect::new((200, 36).into(), (1400, 964).into());
    let repos = [
        ("doc tab", doc_tab(0, 0.5, false)),
        ("doc tab wide", doc_tab(1, 0.5, true)),
        ("doc suggestions", doc_suggestions()),
        ("code diff", code_diff()),
        ("findings", findings_view()),
        ("listed review", listed_review(false)),
        ("listed review flat", listed_review(true)),
    ];
    for (name, v) in repos {
        let layout = repos_layout(&v, panel);
        let a = layout.clone();
        let b = layout.clone();
        out.push(case(
            name,
            Drawn {
                repos: Some(layout),
                ..Drawn::default()
            },
            move |p| repos_hit(&a, p).is_some(),
            // As `repos_control_at`.
            move |p| {
                let mut controls = (b.lines.iter().map(|(line, ..)| *line))
                    .chain(b.buttons.iter().map(|(_, r)| *r))
                    .chain(b.detail_tabs.iter().map(|(_, r)| *r))
                    .chain(b.modes.iter().flat_map(|(_, parts)| parts.clone()))
                    .chain([b.branch])
                    .chain(b.more)
                    .chain(b.branch_menu.iter().flat_map(|(_, rows)| rows.clone()));
                controls.any(|r| r.to_f64().contains(p))
            },
        ));
    }

    for (name, v) in [
        ("worktrees", super::super::worktrees::tests::view()),
        ("worktrees long", super::super::worktrees::tests::long()),
    ] {
        let layout = worktrees_layout(&v, size);
        let (a, av) = (layout.clone(), v.clone());
        let (b, bv) = (layout.clone(), v);
        out.push(case(
            name,
            Drawn {
                worktrees: Some(layout),
                ..Drawn::default()
            },
            move |p| worktrees_hit(&av, &a, p).is_some_and(|hit| hit != WorktreesHit::Panel),
            // As the panel's `control_at`.
            move |p| {
                !matches!(
                    worktrees_hit(&bv, &b, p),
                    None | Some(WorktreesHit::Panel | WorktreesHit::Query)
                )
            },
        ));
    }

    for timed_out in [false, true] {
        let rect = Rect::new((300, 100).into(), (800, 600).into());
        let layout = placeholder_layout(rect, timed_out);
        let rects: Vec<Rect> = layout.retry.into_iter().chain(layout.close).collect();
        let (a, b) = (rects.clone(), rects);
        out.push(case(
            format!("placeholder {timed_out}"),
            Drawn {
                placeholders: vec![(rect, layout)],
                ..Drawn::default()
            },
            move |p| on(&a, p),
            move |p| on(&b, p),
        ));
    }

    let tabs = [
        ("feature_tab_plan_ready", feature_tab_plan_ready()),
        ("feature_tab_discover_brief", feature_tab_discover_brief()),
        (
            "feature_tab_discover_decisions",
            feature_tab_discover_decisions(),
        ),
        (
            "feature_tab_discover_research",
            feature_tab_discover_research(),
        ),
        ("feature_tab_plan_long", feature_tab_plan_long()),
        ("feature_tab_resume", feature_tab_resume()),
        ("feature_tab_verify_failed", feature_tab_verify_failed()),
        (
            "feature_tab_verify_regressed",
            feature_tab_verify_regressed(),
        ),
        ("feature_tab_verify_machine", feature_tab_verify_machine()),
        ("feature_tab_verify_running", feature_tab_verify_running()),
        ("feature_tab_fix_plan", feature_tab_fix_plan()),
        ("feature_tab_verify_fixes", feature_tab_verify_fixes()),
        ("feature_tab_open_round", feature_tab_open_round()),
        ("feature_tab_ship_blocked", feature_tab_ship_blocked()),
        ("feature_tab_ship_checking", feature_tab_ship_checking()),
        ("feature_tab_ship_routes", feature_tab_ship_routes()),
        ("feature_tab_ship_finish", feature_tab_ship_finish()),
        ("feature_tab_ship_live", feature_tab_ship_live()),
        ("feature_tab_ship_cards", feature_tab_ship_cards()),
        ("feature_tab_ship_after", feature_tab_ship_after()),
        ("feature_tab_ship_conflicts", feature_tab_ship_conflicts()),
        ("feature_tab_ship_ci", feature_tab_ship_ci()),
        ("feature_tab_ship_base_ci", feature_tab_ship_base_ci()),
        ("feature_tab_ship_stopped", feature_tab_ship_stopped()),
        ("feature_tab_approved", feature_tab_approved()),
        ("feature_tab_locked", feature_tab_locked()),
        ("feature_tab_start_over", feature_tab_start_over()),
        ("feature_tab_done", feature_tab_done()),
        ("feature_tab_review_page", feature_tab_review_page()),
        ("feature_tab_review_code", feature_tab_review_code()),
        ("feature_tab_review_ready", feature_tab_review_ready()),
        ("feature_tab_review_done", feature_tab_review_done()),
        ("feature_tab_review_fixes", feature_tab_review_fixes()),
        ("feature_tab_later", feature_tab_later()),
        ("feature_tab_picks_later", feature_tab_picks_later()),
        ("feature_tab_picks_running", feature_tab_picks_running()),
        ("feature_tab_milestone_mode", feature_tab_milestone_mode()),
        ("feature_tab_held", feature_tab_held()),
        ("feature_tab_review_rounds", feature_tab_review_rounds()),
        ("feature_tab_fixed_code", feature_tab_fixed_code()),
        ("feature_tab_fixing", feature_tab_fixing()),
        ("feature_tab_ship_picks", feature_tab_ship_picks()),
        ("feature_tab_unfolded", feature_tab_unfolded()),
        ("feature_tab_repos", feature_tab_repos()),
        ("feature_tab_shipped", feature_tab_shipped()),
        ("feature_tab_retro_writing", feature_tab_retro_writing()),
        ("feature_tab_retro_written", feature_tab_retro_written()),
        ("feature_tab_repos_failed", feature_tab_repos_failed()),
        ("feature_tab_repos_error", feature_tab_repos_error()),
        ("feature_tab_more_repos", feature_tab_more_repos()),
        ("feature_tab_more_repos_mid", feature_tab_more_repos_mid()),
        ("feature_tab_rail_wrap", feature_tab_rail_wrap()),
        ("feature_tab_manual_comment", feature_tab_manual_comment()),
        ("feature_tab_manual_search", feature_tab_manual_search()),
        ("feature_tab_manual_select", feature_tab_manual_select()),
        ("feature_tab_manual_pages", feature_tab_manual_pages()),
        (
            "feature_tab_manual_hand_back",
            feature_tab_manual_hand_back(),
        ),
        ("feature_tab_manual_rounds", feature_tab_manual_rounds()),
        ("feature_tab_fix_groups", feature_tab_fix_groups()),
        (
            "feature_tab_ai_review_history",
            feature_tab_ai_review_history(),
        ),
        ("tab_findings", tab_findings()),
        ("tab_checks", tab_checks()),
        ("tab_plan_review_final", tab_plan_review_final()),
        ("feature_tab_brief", feature_tab_brief(false)),
        ("feature_tab_manual_test", feature_tab_manual_test(true)),
        ("tab_plan_review", tab_plan_review(true)),
    ];
    let frame = Rect::new((200, 36).into(), (1400, 964).into());
    for (name, v) in tabs {
        let v = FeatureTabView { hover: None, ..v };
        let layout = feature_tab_layout(&v, frame);
        // As `feature_tab_control_at`; the whole tab takes a press, so its
        // outlines must be hands.
        let hand = |layout: FeatureTabLayout, v: FeatureTabView| {
            move |p: Point<f64, Logical>| {
                !matches!(
                    layout.hit(&v, p.to_i32_round()),
                    None | Some(
                        FeatureTabHit::Tab
                            | FeatureTabHit::Column(_)
                            | FeatureTabHit::AgentPickOff(..)
                            | FeatureTabHit::Finding(_)
                    )
                )
            }
        };
        out.push(case(
            name,
            Drawn {
                features: Some((v.clone(), layout.clone())),
                ..Drawn::default()
            },
            hand(layout.clone(), v.clone()),
            hand(layout, v),
        ));
    }

    // The welcome screen, its project menu, the key help, the scrollback.
    for naming in [false, true] {
        let mut v = welcome();
        if naming {
            v.naming = Some(crate::ui::text_field::TextField::from("aft").line());
        }
        let layout = welcome::welcome_drawn(&v, size);
        let drawn = Drawn {
            welcome: Some(layout.clone()),
            ..Drawn::default()
        };
        let hit = move |p: Point<f64, Logical>| {
            welcome_hint(&v, &layout, p).is_some()
                || crate::projects::welcome::welcome_hit(&layout, p).is_some()
        };
        out.push(case(format!("welcome {naming}"), drawn, hit.clone(), hit));
    }

    for (name, v) in [("project menu", project_menu()), ("project form", form())] {
        let layout = project_menu_layout(&v, size);
        let (a, b, va, vb) = (layout.clone(), layout.clone(), v.clone(), v);
        out.push(case(
            name,
            Drawn {
                project_menu: Some(layout),
                ..Drawn::default()
            },
            move |p| project_menu_hit(&va, &a, p).is_some_and(|h| h != MenuHit::Panel),
            move |p| project_menu_control(&vb, &b, p),
        ));
    }

    // The project settings; its search and its field show the caret's
    // pointer, not a hand.
    for (i, v) in (crate::projects::settings_panel::fixtures::views().into_iter()).enumerate() {
        let layout = stats_layout(&v, size);
        let (a, b, va, vb) = (layout.clone(), layout.clone(), v.clone(), v);
        out.push(case(
            format!("project settings {i}"),
            Drawn {
                settings: Some(layout),
                ..Drawn::default()
            },
            move |p| stats_hit(&va, &a, p).is_some_and(|h| h != StatsHit::Panel),
            move |p| crate::projects::settings_panel::control(&vb, &b, p),
        ));
    }

    for pinned in [false, true] {
        let painter = Painter::new();
        let help = help();
        let layout = painter.help_layout_within(&help, (1500, 900).into(), pinned, 1.0);
        let panel = help_rect(&layout, Rectangle::new((0, 0).into(), size));
        let spots = painter.help_spots(&help, &layout, panel.loc, 1.0);
        let drawn = HelpDrawn { panel, spots };
        let (a, b) = (drawn.clone(), drawn.clone());
        out.push(case(
            format!("help {pinned}"),
            Drawn {
                help: Some(drawn),
                ..Drawn::default()
            },
            move |p| a.hit(p).is_some_and(|h| h != HelpHit::Panel),
            move |p| b.hit(p).is_some_and(|h| h != HelpHit::Panel),
        ));
    }

    for open in [false, true] {
        let v = ScrollbackView {
            panel: Rectangle::new((100, 50).into(), (600, 400).into()),
            title: "Scrollback · zsh".into(),
            note: "500 lines".into(),
            rows: Vec::new(),
            first: 40,
            part: 0.0,
            overscroll: 0.0,
            total: 500,
            hints: vec![
                ("Ctrl+C".into(), "copy".into()),
                ("Esc".into(), "close".into()),
            ],
            hover: None,
            search: open.then(|| SearchBar {
                query: crate::ui::text_field::TextField::from("err").line(),
                placeholder: "Find".into(),
                count: "2 of 9".into(),
                found: true,
                focused: true,
                whole: false,
            }),
            ticks: Vec::new(),
            keys: Vec::new(),
        };
        let layout = scrollback::scrollback_drawn(&v);
        let (a, b, va, vb) = (layout.clone(), layout.clone(), v.clone(), v);
        out.push(case(
            format!("scrollback {open}"),
            Drawn {
                scrollback: Some(layout),
                ..Drawn::default()
            },
            move |p| scrollback_hit(&va, &a, p).is_some_and(|h| h != ScrollbackHit::Panel),
            move |p| scrollback_hit(&vb, &b, p).is_some_and(ScrollbackHit::is_control),
        ));
    }

    out
}

/// Each outline takes a press at its centre; each spot the pointer is a
/// hand over is outlined.
#[test]
fn every_outline_takes_a_press_and_every_hand_is_outlined() {
    let size = output();
    let mut wrong = Vec::new();
    for c in cases() {
        let (popups, base) = hit_rects(&c.drawn, size, 40);
        let outlines: Vec<Rect> = popups.into_iter().chain(base).collect();
        for r in &outlines {
            // A sliver scrolled almost out of sight: its centre rounds off it.
            if r.size.w < 2 || r.size.h < 2 {
                continue;
            }
            let f = r.to_f64();
            let centre = Point::from((f.loc.x + f.size.w / 2.0, f.loc.y + f.size.h / 2.0));
            if !(c.takes)(centre) {
                wrong.push(format!("{}: {r:?} outlined, takes no press", c.name));
            }
        }
        'grid: for y in (0..size.h).step_by(3) {
            for x in (0..size.w).step_by(3) {
                let pos = Point::from((x as f64, y as f64));
                if (c.hand)(pos) && !on(&outlines, pos) {
                    wrong.push(format!("{}: a hand at {x},{y}, not outlined", c.name));
                    break 'grid;
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
