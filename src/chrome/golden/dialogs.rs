//! The dialogs and panels of identity, machines, restart and AI work stats.

use super::*;

/// The git identity dialog, and with a bad email.
pub(super) fn identity_cases() -> Vec<Case> {
    [("identity", false), ("identity_error", true)]
        .map(|(name, error)| {
            case(name, move |painter, theme, scale| {
                let size = IDENTITY_OUTPUT.into();
                let panel = crate::chrome::identity_layout(size, error).panel;
                let buffer =
                    painter.identity_dialog(&identity(error), size, scale, theme.palette());
                (buffer, shadowed(panel.size.w, scale))
            })
        })
        .into()
}

/// The home setup form, page by page.
pub(super) fn home_setup_cases() -> Vec<Case> {
    (crate::projects::home_setup::form::tests::pages().into_iter())
        .map(|(name, view)| {
            case(name, move |painter, theme, scale| {
                let layout = crate::chrome::home_setup_layout(&view, IDENTITY_OUTPUT.into());
                let buffer = painter.home_setup_in(&view, &layout, scale, theme.palette());
                (buffer, shadowed(layout.panel.size.w, scale))
            })
        })
        .collect()
}

/// The dialog connecting a machine.
pub(super) fn machine_cases() -> Vec<Case> {
    let names = ["machine", "machine_connecting", "machine_failed"];
    (names.into_iter().enumerate())
        .map(|(i, name)| {
            case(name, move |painter, theme, scale| {
                let size = IDENTITY_OUTPUT.into();
                let view = machine(i);
                let panel = crate::chrome::machine_layout(&view, size).panel;
                let buffer = painter.machine_dialog(&view, size, scale, theme.palette());
                (buffer, shadowed(panel.size.w, scale))
            })
        })
        .collect()
}

/// The machines panel, case by case of `machines_case`.
pub(super) fn machines_panel_cases() -> Vec<Case> {
    let names = [
        "machines_connected",
        "machines_failed",
        "machines_add",
        "machines_armed",
        "machines_edit",
        "machines_edit_trying",
        "machines_edit_failed",
        "machines_edit_addresses",
        "machines_same_machine",
        "machines_placement",
    ];
    (names.into_iter().enumerate())
        .map(|(i, name)| {
            case(name, move |painter, theme, scale| {
                let size = IDENTITY_OUTPUT.into();
                let view = machines_case(i);
                let panel = crate::chrome::machines_layout(&view, size).panel;
                let buffer = painter.machines_panel(&view, size, scale, theme.palette());
                (buffer, shadowed(panel.size.w, scale))
            })
        })
        .collect()
}

/// The restart dialog, of a workspace and of a feature's sandbox.
pub(super) fn restart_cases() -> Vec<Case> {
    [("restart", false), ("restart_sandbox", true)]
        .map(|(name, sandbox)| {
            case(name, move |painter, theme, scale| {
                let size = RESTART_OUTPUT.into();
                let view = restart(sandbox);
                let panel = crate::chrome::restart_layout(size, view.rows.len(), view.action).panel;
                let buffer = painter.restart_dialog(&view, size, scale, theme.palette());
                (buffer, shadowed(panel.size.w, scale))
            })
        })
        .into()
}

/// The git identity dialog: filled from the GitHub account, the pointer
/// on Save and retry; else (`error`) a bad email said, the keyboard on
/// the scope, kept for the failed repository only.
pub(super) fn identity(error: bool) -> crate::chrome::IdentityView {
    crate::chrome::IdentityView {
        body: "They go on every commit. Once saved, Commit and push runs again.".into(),
        name: Line::from("Octo Cat"),
        email: Line::from(if error {
            "octo cat"
        } else {
            "42+octo@users.noreply.github.com"
        }),
        focus: if error {
            crate::chrome::IdentityFocus::Scope
        } else {
            crate::chrome::IdentityFocus::Email
        },
        global: !error,
        only: "Only assettag-api".into(),
        error: error.then(|| "That email doesn't look right: it needs an @ and no spaces.".into()),
        hover: (!error).then_some(crate::chrome::IdentityHit::Button(1)),
        keys: if error {
            vec![("Tab", "next"), ("Space", "switch"), ("Esc", "close")]
        } else {
            vec![("Tab", "next"), ("Esc", "close")]
        },
    }
}

pub(super) const IDENTITY_OUTPUT: (i32, i32) = (870, 720);

// ------------------------------------------------------- connect a machine

/// The dialog connecting a machine: empty, connecting, and after a failure
/// with what to do about it.
pub(super) fn machine(case: usize) -> crate::chrome::MachineView {
    use crate::ui::text_field::TextField;
    let mut target = TextField::default();
    if case > 0 {
        target.set("ana@build-box");
    }
    let (body, error, how, buttons, keys): (&str, _, _, &[&str], Vec<_>) = match case {
        0 => (
            "Agents and checks can run there. It uses your SSH keys.",
            None,
            None,
            &["Cancel", "Connect"],
            vec![("Tab", "next"), ("Esc", "close")],
        ),
        1 => (
            "herdr 0.9.5, starting its server\u{2026}",
            None,
            None,
            &["Stop"],
            vec![("Esc", "stop")],
        ),
        _ => (
            "Agents and checks can run there. It uses your SSH keys.",
            Some("It didn't accept any of your SSH keys.".to_owned()),
            Some(
                "Add a key with ssh-copy-id ana@build-box. A locked key needs ssh-add.".to_owned(),
            ),
            &["Cancel", "Copy command", "Try again"],
            vec![("Tab", "next"), ("Alt+X", "fix"), ("Esc", "close")],
        ),
    };
    crate::chrome::MachineView {
        body: body.into(),
        target: target.line(),
        name: TextField::default().line(),
        name_hint: if case > 0 {
            "build-box".into()
        } else {
            String::new()
        },
        focus: crate::chrome::MachineFocus::Target,
        error,
        how,
        buttons: buttons.iter().map(|b| (*b).to_owned()).collect(),
        busy: case == 1,
        hover: (case == 0).then_some(crate::chrome::MachineHit::Button(1)),
        keys,
    }
}

// ------------------------------------------------------- machines panel

/// The machines panel: a connected machine with three runs, the keyboard
/// on a run's button; a failed one with what to do and its fix; the add
/// row; a machine Del was pressed on once; then the connected one's edit
/// form: open with the keyboard in its address, trying the new address,
/// the address reaching another machine, and two addresses with the
/// keyboard in the second and the pointer on its ×; then the connected one
/// found to be the same machine as another saved one.
pub(super) fn machines_panel(case: usize) -> crate::chrome::MachinesPanelView {
    use crate::chrome::{Dot, MachineDetailView, MachineEditView, MachineRowView, MachineRunView};
    use crate::chrome::{MachinesFocus, MachinesHit, MachinesPanelView};
    let strings = |xs: &[&str]| xs.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
    let failed = case == 1;
    let row = |name: &str, address: &str, state: &str, dot, armed| MachineRowView {
        name: name.into(),
        address: address.into(),
        state: state.into(),
        dot,
        armed,
    };
    let mut rows = vec![
        row(
            "ZenBook",
            "lga@zenbook-office",
            "connected",
            Dot::Done,
            false,
        ),
        row(
            "Build box",
            "ana@build-box",
            if failed { "failed" } else { "off" },
            if failed { Dot::Failed } else { Dot::Idle },
            case == 3,
        ),
    ];
    let run = |title: &str, detail: &str, dot, buttons: &[&str]| MachineRunView {
        title: title.into(),
        detail: detail.into(),
        dot,
        buttons: strings(buttons),
    };
    let zenbook = MachineDetailView {
        name: "ZenBook".into(),
        dot: Dot::Done,
        facts: strings(&[
            "lga@zenbook-office",
            "up 2h 5m \u{b7} herdr 0.9.3 \u{b7} load 1.2 / 8",
            "id 4f2a9c",
        ]),
        problem: None,
        how: None,
        runs: vec![
            run(
                "asset-tag \u{b7} Build agent",
                "Claude \u{b7} your turn \u{b7} 12m",
                Dot::Blocked,
                &["Show", "Stop", "Open feature"],
            ),
            run(
                "asset-tag \u{b7} Verify checks",
                "3 of 5 checks passed \u{b7} 4m",
                Dot::Working,
                &["Show", "Open feature"],
            ),
            run(
                "asset-tag \u{b7} sandbox",
                "running \u{b7} 40m",
                Dot::Done,
                &["Show", "Stop", "Open feature"],
            ),
        ],
        no_runs: "Nothing runs there".into(),
        buttons: strings(&["Remove", "Edit", "Disconnect"]),
        edit: None,
    };
    let build_box = MachineDetailView {
        name: "Build box".into(),
        dot: if failed { Dot::Failed } else { Dot::Idle },
        facts: strings(&["ana@build-box"]),
        problem: failed.then(|| "It didn't accept any of your SSH keys.".to_owned()),
        how: failed.then(|| {
            "Add a key with ssh-copy-id ana@build-box. A locked key needs ssh-add.".to_owned()
        }),
        runs: Vec::new(),
        no_runs: "Connect it to see what runs there".into(),
        buttons: if failed {
            strings(&["Remove", "Edit", "Copy command", "Connect"])
        } else {
            strings(&["Remove", "Edit", "Connect"])
        },
        edit: None,
    };
    let (selected, detail, focus, hover) = match case {
        0 => (
            0,
            Some(zenbook),
            MachinesFocus::Run(0, 1),
            Some(MachinesHit::Row(1)),
        ),
        1 => (
            1,
            Some(build_box),
            MachinesFocus::List,
            Some(MachinesHit::Button(2)),
        ),
        2 => (2, None, MachinesFocus::List, Some(MachinesHit::Hint(0))),
        3 => (1, Some(build_box), MachinesFocus::List, None),
        8 => {
            rows.push(row(
                "ZenBook Office",
                "lga-asset@zenbook-office",
                "connected",
                Dot::Done,
                false,
            ));
            let mut zenbook = zenbook;
            zenbook.facts.push("Same machine as ZenBook Office".into());
            zenbook.buttons = strings(&["Merge ZenBook Office", "Remove", "Edit", "Disconnect"]);
            (0, Some(zenbook), MachinesFocus::List, None)
        }
        _ => {
            let (busy, failed) = (case == 5, case == 6);
            let addresses = if case == 7 {
                vec![
                    Line::from("lga-asset@zenbook-office"),
                    Line::from("lga-asset@192.168.101.14"),
                ]
            } else {
                vec![Line::from("lga@zenbook-home")]
            };
            let edit = MachineEditView {
                name: Line::from("ZenBook"),
                addresses,
                error: failed
                    .then(|| "That address reaches another machine, not ZenBook".to_owned()),
                how: failed.then(|| {
                    "It calls itself fedora-home. Check the address, or save it anyway.".to_owned()
                }),
                progress: busy.then(|| "SSH reached, looking around\u{2026}".to_owned()),
                buttons: if busy {
                    strings(&["Stop"])
                } else if failed {
                    strings(&["Cancel", "Save anyway", "Try again"])
                } else {
                    strings(&["Cancel", "Save"])
                },
                busy,
            };
            let mut zenbook = zenbook;
            zenbook.runs.truncate(1);
            zenbook.edit = Some(edit);
            let (focus, hover) = match case {
                4 => (
                    MachinesFocus::EditAddress(0),
                    Some(MachinesHit::EditButton(0)),
                ),
                5 => (MachinesFocus::EditAddress(0), None),
                7 => (
                    MachinesFocus::EditAddress(1),
                    Some(MachinesHit::EditRemoveAddress(1)),
                ),
                _ => (MachinesFocus::EditButton(2), None),
            };
            (0, Some(zenbook), focus, hover)
        }
    };
    MachinesPanelView {
        tab: crate::chrome::MachinesTab::Machines,
        rows,
        selected,
        first: 0,
        detail,
        focus,
        runs_first: 0,
        hover,
        hints: [
            ("Up / Down", "move"),
            ("Tab", "next button"),
            ("Enter", "press"),
            ("Del", "remove"),
            ("Esc", "close"),
        ]
        .map(|(k, a)| (k.to_owned(), a.to_owned()))
        .into(),
    }
}

/// The Placement page: the open project's stages, the second focused, the
/// pointer over the first's button.
pub(super) fn machines_placement() -> crate::chrome::MachinesPanelView {
    use crate::chrome::MachinesPanelView;
    use crate::chrome::{Dot, MachineDetailView, MachineRunView, MachinesFocus, MachinesHit};
    let stage = |title: &str, detail: &str, dot, button: &str| MachineRunView {
        title: title.into(),
        detail: detail.into(),
        dot,
        buttons: vec![button.into()],
    };
    MachinesPanelView {
        tab: crate::chrome::MachinesTab::Placement,
        rows: Vec::new(),
        selected: 0,
        first: 0,
        detail: Some(MachineDetailView {
            name: "asset-tag".into(),
            dot: Dot::Idle,
            facts: vec![
                "Where each stage runs when a feature doesn't choose its own (Ctrl+Shift+W on its page)"
                    .into(),
            ],
            problem: None,
            how: None,
            runs: vec![
                stage("Discover", "Every feature follows this", Dot::Done, "Runs here"),
                stage("Build", "2 features choose their own", Dot::Done, "Runs on ZenBook"),
                stage("Verify", "Every feature follows this", Dot::Done, "Least busy"),
                stage("Manual test", "1 feature chooses its own", Dot::Blocked, "Runs on Build box"),
            ],
            no_runs: String::new(),
            buttons: Vec::new(),
            edit: None,
        }),
        focus: MachinesFocus::Run(1, 0),
        runs_first: 0,
        hover: Some(MachinesHit::RunButton(0, 0)),
        hints: [
            ("Up / Down", "move"),
            ("Left / Right", "machine"),
            ("Ctrl+PgUp", "machines"),
            ("Esc", "close"),
        ]
        .map(|(k, a)| (k.to_owned(), a.to_owned()))
        .into(),
    }
}

/// Case `case` of `MACHINES_PANEL`.
pub(super) fn machines_case(case: usize) -> crate::chrome::MachinesPanelView {
    match case {
        9 => machines_placement(),
        _ => machines_panel(case),
    }
}

// ------------------------------------------------------- restart dialog

/// The restart dialog: a workspace's commands, one exited and one unchecked,
/// and what a feature's sandbox would run, the cursor on one to leave out.
pub(super) fn restart(sandbox: bool) -> crate::chrome::RestartView {
    let row = |label: &str, place: &str, exited: bool, checked: bool| crate::chrome::RestartRow {
        label: label.into(),
        place: place.into(),
        exited,
        checked,
    };
    match sandbox {
        false => crate::chrome::RestartView {
            title: "Restart which commands in \u{201c}api\u{201d}?".into(),
            body: "The checked ones stop and run again; a new command is asked about",
            action: "Restart",
            rows: vec![
                row("runserver", "~/work/api", false, true),
                row("celery worker", "~/work/api", true, true),
                row("pytest", "~/work/api", false, false),
            ],
            cursor: 0,
            top: 0,
            selected: 1,
            hover: None,
        },
        true => crate::chrome::RestartView {
            title: "Run which commands in this sandbox?".into(),
            body: "The checked ones run inside it; this feature keeps the choice",
            action: "Start",
            rows: vec![
                row(
                    "python manage.py migrate",
                    "backend \u{b7} runs first",
                    false,
                    true,
                ),
                row("python manage.py runserver 9000", "backend", false, true),
                row("celery -A app worker -l INFO", "backend", false, true),
                row("celery -A app beat -l INFO", "backend", false, false),
                row(
                    "nx serve",
                    "frontend \u{b7} main worktree, on dev",
                    false,
                    true,
                ),
            ],
            cursor: 3,
            top: 0,
            selected: 1,
            hover: None,
        },
    }
}

/// What the restart dialog is painted on.
pub(super) const RESTART_OUTPUT: (i32, i32) = (1280, 720);

// ------------------------------------------------------------ feature tab

/// An output as small as the panel fits on.
pub(super) const STATS_OUTPUT: (i32, i32) = (870, 720);

/// The stats panel with nothing kept, read, in a feature's detail, after
/// a failed read, and on its Agents tab, each from a fake index view.
pub(super) fn stats_views() -> [crate::chrome::StatsView; 6] {
    use crate::ai_work::panel::fixtures;
    use crate::ai_work::stats::View;
    let empty = fixtures::panel(|scope| {
        Some(Ok(View {
            scope,
            ..View::default()
        }))
    });
    let loaded = fixtures::panel(|scope| Some(Ok(fixtures::view(scope))));
    let detail = fixtures::detail_panel();
    let error = fixtures::panel(|_| Some(Err("database disk image is malformed".into())));
    let mut agents = fixtures::panel(|_| None);
    agents.scope.tab = crate::ai_work::stats::Tab::Agents;
    agents.view = Some(Ok(fixtures::view(agents.scope.clone())));
    // The pointer on the second feature's trash button.
    let mut delete = fixtures::panel(|scope| Some(Ok(fixtures::view(scope))));
    delete.hover = Some(crate::chrome::StatsHit::Delete(1));
    [empty, loaded, detail, error, agents, delete].map(|panel| panel.view(fixtures::NOW))
}

/// The stats panel, case by case of `stats_views`, then the project
/// settings, painted as it is.
pub(super) fn stats_cases() -> Vec<Case> {
    let names = [
        "stats_empty",
        "stats_loaded",
        "stats_detail",
        "stats_error",
        "stats_agents",
        "stats_delete_hover",
        "settings_repos",
        "settings_flow",
        "settings_edit",
        "settings_sandbox",
        "settings_search",
        "settings_agents",
        "settings_repo",
        "settings_rail",
        "settings_compare",
        "settings_shared",
        "settings_repo_shared_file",
    ];
    (names.into_iter().enumerate())
        .map(|(i, name)| {
            case(name, move |painter, theme, scale| {
                let size = STATS_OUTPUT.into();
                let settings = crate::projects::settings_panel::fixtures::views();
                let view = &(stats_views().into_iter().chain(settings)).nth(i).unwrap();
                let panel = crate::chrome::stats_layout(view, size).panel;
                let buffer = painter.stats_panel(view, size, scale, theme.palette());
                (buffer, shadowed(panel.size.w, scale))
            })
        })
        .collect()
}
