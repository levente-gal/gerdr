//! The main chrome's fixtures and cases: sidebar, tab strip, pane bars,
//! popups, dialogs over the whole output, and the footer.

use super::*;

pub(super) fn workspaces() -> Vec<WorkspaceView> {
    vec![
        WorkspaceView {
            name: "gerdr".into(),
            kind: WorkspaceKind::Project,
            status: Some(AgentStatus::Blocked),
            branch: Some("main".into()),
            git: Some(std::sync::Arc::new(GitStatus {
                branch: Some("main".into()),
                dirty: true,
                ahead: 2,
                behind: 1,
                worktrees: Vec::new(),
                here: None,
                root: None,
                ..GitStatus::default()
            })),
            place: "gerdr, gerdr/src".into(),
            activity: "2 tabs · claude working, zsh".into(),
            icon: None,
            more_agents: Vec::new(),
            ci: None,
            folded: false,
            restart: false,
            picks: Vec::new(),
            errors: 0,
            feature: None,
            side: false,
            checks_open: false,
        },
        WorkspaceView {
            name: "~".into(),
            kind: WorkspaceKind::Terminal,
            status: None,
            branch: None,
            git: None,
            place: String::new(),
            activity: String::new(),
            icon: None,
            more_agents: Vec::new(),
            ci: None,
            folded: false,
            restart: false,
            picks: Vec::new(),
            errors: 0,
            feature: None,
            side: false,
            checks_open: false,
        },
    ]
}

pub(super) fn agents() -> Vec<Vec<AgentView>> {
    vec![
        vec![AgentView {
            key: crate::agents::AgentKey::Herdr("p1".into()),
            dir: None,
            status: AgentStatus::Blocked,
            kind: "claude".into(),
            name: Some("reviewer".into()),
            model: None,
            lines: vec![
                AgentLine::Title("Reviewing the split".into()),
                AgentLine::Field("Folder".into(), "gerdr/src".into()),
                AgentLine::Field("Tokens".into(), "12k".into()),
            ],
            closable: false,
            subagents: Vec::new(),
            inbox: false,
            test: None,
            icon: crate::agents::icons::AgentIcon::Claude,
            paused: false,
            turn: false,
            check: false,
        }],
        vec![],
    ]
}

/// An agent of each kind and state, to look at their badges.
pub(super) fn many_agents() -> Vec<Vec<AgentView>> {
    use crate::agents::icons::AgentIcon::*;
    use crate::github::ci::CiState;
    let base = agents().remove(0).remove(0);
    let card = |icon, kind: &str, status, test| AgentView {
        key: crate::agents::AgentKey::Herdr(kind.into()),
        kind: kind.into(),
        name: None,
        status,
        test,
        icon,
        ..base.clone()
    };
    let rows = [
        (Claude, "claude", AgentStatus::Working, None),
        (Codex, "codex", AgentStatus::Done, None),
        (Cursor, "cursor", AgentStatus::Working, None),
        (OpenCode, "opencode", AgentStatus::Blocked, None),
        (Copilot, "copilot", AgentStatus::Idle, None),
        (Amp, "amp", AgentStatus::Done, None),
        (Qwen, "qwen", AgentStatus::Idle, None),
        (Kimi, "kimi", AgentStatus::Idle, None),
        (Grok, "grok", AgentStatus::Idle, None),
        (Kiro, "kiro", AgentStatus::Idle, None),
        (Cline, "cline", AgentStatus::Idle, None),
        (Devin, "devin", AgentStatus::Idle, None),
        (Antigravity, "agy", AgentStatus::Idle, None),
        (Mastra, "mastracode", AgentStatus::Idle, None),
        (Generic, "droid", AgentStatus::Unknown, None),
        (
            Test,
            "cargo test",
            AgentStatus::Working,
            Some(CiState::Running),
        ),
        (Test, "npm test", AgentStatus::Done, Some(CiState::Passed)),
        (Test, "pytest", AgentStatus::Done, Some(CiState::Failed)),
    ];
    let cards = rows
        .into_iter()
        .map(|(icon, kind, status, test)| card(icon, kind, status, test))
        .collect();
    vec![cards, vec![]]
}

/// The tab strip of `tabs`, the second shown, the prefix armed, and
/// back to go to but nothing forward.
pub(super) fn strip_view() -> TabStripView {
    let mut view = TabStripView::plain(tabs(), 1, true, ThemeMode::System);
    view.nav = (true, false);
    view
}

pub(super) fn tabs() -> Vec<TabView> {
    vec![
        TabView {
            title: "gerdr".into(),
            status: Some(AgentStatus::Working),
            branch: Some("main".into()),
            place: "gerdr".into(),
            activity: "claude working · cargo build".into(),
            restart: Some(true),
            github: false,
            agent: Some(crate::agents::icons::AgentIcon::Claude),
            zoomed: false,
            pinned: false,
            stage: None,
            running: false,
        },
        TabView {
            title: "zsh".into(),
            activity: "cargo watch".into(),
            restart: Some(false),
            github: false,
            ..Default::default()
        },
        TabView::default(),
    ]
}

/// A terminal's bar, its command exited, restart hovered.
pub(super) fn pane_bar() -> PaneBarView {
    let pane = Rect::new((0, 0).into(), (700, 400).into());
    PaneBarView {
        rect: crate::chrome::pane_bar_rects(pane).0,
        label: "npm run dev -- --port 3000".into(),
        note: Some("exited"),
        status: BarStatus::Exited,
        can_restart: true,
        can_stop: false,
        can_back: false,
        can_forward: false,
        buttons: BarButtons::Terminal,
        zoom: None,
        focused: true,
        hover: Some(BarButton::Restart),
        standing: None,
        since: None,
    }
}

pub(super) fn menu() -> MenuView {
    MenuView {
        anchor: Rect::new((150, 0).into(), (28, 34).into()),
        rows: vec![MenuRow {
            label: "Open folder…".into(),
            hint: None,
            enabled: true,
            note: false,
            danger: false,
        }],
        hover: Some(0),
    }
}

/// A right-click menu: key hints, a disabled row, the hover elsewhere.
pub(super) fn full_menu() -> MenuView {
    let row = |label: &str, hint: Option<&str>, enabled| MenuRow {
        label: label.into(),
        hint: hint.map(str::to_owned),
        enabled,
        note: false,
        danger: false,
    };
    MenuView {
        anchor: Rect::new((40, 60).into(), (160, 32).into()),
        rows: vec![
            row("New tab", Some("Ctrl+B c"), true),
            row("Rename…", None, true),
            row("Copy path", None, false),
            row("Close workspace", Some("Ctrl+B Shift+X"), true),
        ],
        hover: Some(3),
    }
}

pub(super) fn toast(action: Option<&str>, level: Level) -> ToastView {
    ToastView {
        id: 7,
        text: "Zed didn't start".into(),
        level,
        action: action.map(str::to_owned),
        // As the label's length sized "Retry" before it was measured.
        button_w: 64,
        leaving: false,
    }
}

pub(super) fn tooltip() -> TooltipView {
    TooltipView {
        text: "Restart what runs here".into(),
        key: Some("Ctrl+B a".into()),
        anchor: Rect::new((300, 48).into(), (24, 24).into()),
        rows: Vec::new(),
        fields: Vec::new(),
    }
}

pub(super) fn placeholder(timed_out: bool) -> PlaceholderView {
    PlaceholderView {
        rect: Rect::new((200, 48).into(), (480, 320).into()),
        label: "Zed".into(),
        since: Instant::now(),
        timed_out,
        closed: false,
        held: false,
    }
}

pub(super) fn help() -> Help {
    Help {
        prefix: "Ctrl+B".into(),
        rows: vec![
            ("c".into(), "new tab".into()),
            ("x / Shift+X".into(), "close tab".into()),
            ("n / p".into(), "next / previous tab".into()),
            ("Shift+P".into(), "projects".into()),
            ("q".into(), "quit".into()),
        ],
        presses: {
            let act = |a| Some(HelpPress::Action(a));
            vec![
                vec![act(Action::NewTab)],
                vec![act(Action::CloseTab); 2],
                vec![act(Action::NextTab), act(Action::PrevTab)],
                vec![act(Action::Projects)],
                vec![act(Action::Quit)],
            ]
        },
    }
}

pub(super) fn switcher() -> SwitcherView {
    let row = |icon,
               label: &str,
               detail: &str,
               kind: &'static str,
               section: Option<&'static str>,
               hits: &[usize]| SwitcherRow {
        icon,
        label: label.into(),
        detail: detail.into(),
        kind,
        section,
        label_hits: hits.to_vec(),
        detail_hits: Vec::new(),
    };
    SwitcherView {
        query: "ger".into(),
        hint: "Switch to…",
        categories: vec!["All", "Workspaces", "Tabs", "Agents", "Folders"],
        category: 0,
        category_hover: Some(2),
        hint_hover: None,
        part: 0.0,
        hints: vec![
            ("Enter".into(), "open".into()),
            ("Alt+Enter".into(), "in a new tab".into()),
            ("Tab".into(), "category".into()),
            ("Esc".into(), "close".into()),
        ],
        rows: vec![
            row(
                ItemIcon::Workspace(WorkspaceKind::Project),
                "gerdr",
                "~/Personal/gerdr · main",
                "workspace",
                Some("Workspaces"),
                &[0, 1, 2],
            ),
            row(ItemIcon::Tab, "2 zsh", "gerdr", "tab", Some("Tabs"), &[]),
            row(
                ItemIcon::Agent(
                    crate::chrome::Badge {
                        icon: crate::agents::icons::AgentIcon::Claude,
                        dot: crate::chrome::Dot::Working,
                    },
                    AgentStatus::Working,
                ),
                "claude",
                "gerdr",
                "agent",
                Some("Agents"),
                &[],
            ),
            row(
                ItemIcon::Folder,
                "~/Personal/herdr",
                "folder",
                "folder",
                Some("Recent folders"),
                &[],
            ),
            row(
                ItemIcon::App,
                "firefox",
                "firefox http://localhost",
                "app",
                None,
                &[],
            ),
        ],
        selected: Some(0),
        hover: Some(3),
        bar: None,
    }
}

pub(super) fn welcome() -> WelcomeView {
    let row = |name: &str, running, current| ProjectRow {
        name: name.into(),
        detail: "3 repos · ~/Work/aft".into(),
        ago: "2h ago".into(),
        running,
        current,
        home: false,
    };
    WelcomeView {
        greeting: "Good evening, lgal".into(),
        subtitle: "Pick up where you left off".into(),
        query: "af".into(),
        rows: vec![
            row("aft", Some(true), true),
            row("a project with a very long name indeed", Some(false), false),
            row("gerdr", None, false),
        ],
        hits: vec![vec![0, 1], vec![], vec![]],
        selected: Some(1),
        hover: Some(WelcomeHit::Row(2)),
        hover_alpha: 16,
        naming: None,
        confirm_forget: None,
        note: Some("herdr isn't installed".into()),
        in_app: true,
        quit_keys: Some("Ctrl+B q".into()),
        scroll: None,
    }
}

pub(super) fn quit() -> QuitView {
    let row = |label: &str, detail: &str, checked| QuitRow {
        label: label.into(),
        detail: detail.into(),
        checked,
    };
    QuitView {
        project: "aft".into(),
        rows: vec![
            row("Terminals and agents", "herdr session", true),
            row("Cursor", "kept running", false),
            row("Don't ask again", "", true),
        ],
        cursor: 1,
        selected: 1,
        hover: Some(QuitHit::Button(0)),
        switch_to: None,
    }
}

pub(super) fn project_menu() -> ProjectMenuView {
    let row = |name: &str, running, current| ProjectRow {
        name: name.into(),
        detail: "3 repos · ~/Work/aft".into(),
        ago: "2h ago".into(),
        running,
        current,
        home: false,
    };
    let project = |row, digit| MenuEntry::Project {
        row,
        digit,
        renaming: None,
        confirm_forget: false,
        hits: vec![0, 1, 2],
    };
    ProjectMenuView {
        query: "blo".into(),
        entries: vec![
            MenuEntry::Section("Current".into()),
            project(row("aft", Some(true), true), None),
            MenuEntry::Section("Recent".into()),
            project(row("gerdr", Some(true), false), Some(1)),
            project(row("blog", Some(false), false), Some(2)),
            MenuEntry::New("New project \"blo\"…".into()),
            MenuEntry::Folder("~/Sites/blogging".into()),
        ],
        selected: Some(3),
        hover: Some(MenuHit::Entry(4)),
        form: None,
        hints: vec![
            ("Enter".into(), "open".into()),
            ("Ctrl+N".into(), "new".into()),
            ("F2".into(), "rename".into()),
            ("Ctrl+E".into(), "settings".into()),
            ("Ctrl+O".into(), "project file".into()),
            ("Ctrl+Q".into(), "stop".into()),
            ("Del".into(), "forget".into()),
            ("Esc".into(), "close".into()),
        ],
        hover_alpha: 16,
        part: 0.0,
        bar: None,
    }
}

pub(super) fn form() -> ProjectMenuView {
    ProjectMenuView {
        query: Line::default(),
        entries: Vec::new(),
        selected: None,
        hover: Some(MenuHit::Field(FormField::Browse)),
        form: Some(FormView {
            name: "blog-v2".into(),
            folder: "~/Sites/blog".into(),
            into: None,
            kind: WorkspaceKind::Project,
            focus: FormField::Folder,
            suggestions: vec!["~/Sites/blog".into(), "~/Sites/blog-old".into()],
            suggestion: Some(0),
            error: Some((FormField::Name, "A project named blog-v2 exists.".into())),
        }),
        hints: vec![("Esc".into(), "back".into())],
        hover_alpha: 16,
        part: 0.0,
        bar: None,
    }
}

pub(super) fn inbox_item(
    id: &str,
    title: &str,
    subtitle: &str,
    icon: InboxIcon,
    tone: InboxTone,
    age: &str,
) -> InboxRow {
    InboxRow::Item(InboxLine {
        id: id.into(),
        title: title.into(),
        subtitle: subtitle.into(),
        icon,
        tone,
        age: age.into(),
        hidden: false,
        buttons: Vec::new(),
        marks: None,
    })
}

pub(super) fn inbox() -> InboxView {
    let label = |icon, title: &str, count, hidden| InboxRow::Label {
        icon,
        title: title.into(),
        count,
        hidden,
        buttons: Vec::new(),
    };
    let button = |label: &str, key: &str| InboxButton {
        label: label.into(),
        key: key.into(),
    };
    use crate::agents::icons::AgentIcon;
    use InboxIcon as I;
    use InboxTone as T;
    let badge = |icon, dot| I::Badge(crate::chrome::Badge { icon, dot });
    let mut rows = vec![
        label(I::Agent, "Agents", 3, 0),
        inbox_item(
            "a1",
            "claude",
            "gerdr · blocked · Allow edit?",
            badge(AgentIcon::Claude, crate::chrome::Dot::Blocked),
            T::Blocked,
            "2m",
        ),
        inbox_item(
            "a2",
            "codex",
            "gerdr-inbox · done",
            badge(AgentIcon::Codex, crate::chrome::Dot::Done),
            T::Done,
            "14m",
        ),
        inbox_item(
            "a3",
            "claude",
            "aft · working",
            badge(AgentIcon::Claude, crate::chrome::Dot::Working),
            T::Working,
            "1h",
        ),
        {
            let mut row = label(I::Failed, "Services", 2, 0);
            if let InboxRow::Label { buttons, .. } = &mut row {
                *buttons = vec![button("Dismiss all", "Ctrl+Del")];
            }
            row
        },
        inbox_item(
            "s1",
            "TypeError: cannot read 'id' of undefined",
            "api · npm run dev · 3 times",
            I::Failed,
            T::Failed,
            "4m",
        ),
        inbox_item(
            "s2",
            "worker stopped",
            "api · cargo run --bin worker",
            I::Failed,
            T::Failed,
            "1h",
        ),
        // Folded to its count until shown (Alt+I).
        {
            let mut row = label(I::Failed, "Ignored errors", 3, 0);
            if let InboxRow::Label { buttons, .. } = &mut row {
                *buttons = vec![button("Show", "Alt+I")];
            }
            row
        },
        label(I::Repo, "Repos", 3, 1),
        {
            let mut row = inbox_item("g1", "gerdr", "gerdr · main", I::Repo, T::Attention, "");
            if let InboxRow::Item(line) = &mut row {
                line.marks = Some(crate::chrome::InboxMarks {
                    dirty: true,
                    ahead: 2,
                    ..Default::default()
                });
            }
            row
        },
        inbox_item(
            "g2",
            "fix-scroll",
            "gerdr · worktree · merged",
            I::Worktree,
            T::Attention,
            "",
        ),
        inbox_item(
            "c2",
            "main",
            "gerdr · main · CI failed",
            I::Failed,
            T::Failed,
            "",
        ),
        label(I::PullRequest, "Pull requests", 2, 0),
        inbox_item(
            "c1",
            "Speed up popup paint",
            "gerdr · #41 · review asked",
            I::PullRequest,
            T::Review,
            "",
        ),
        inbox_item(
            "c3",
            "Group the inbox",
            "gerdr · #44 · CI failed",
            I::PullRequest,
            T::Failed,
            "",
        ),
        label(I::Ticket, "Tickets", 3, 0),
        inbox_item(
            "k1",
            "Inbox grouping",
            "o/tickets#12 · In progress",
            I::Ticket,
            T::Info,
            "",
        ),
        inbox_item(
            "k2",
            "Linear token scope",
            "ENG-41 · Todo",
            I::Ticket,
            T::Info,
            "",
        ),
        inbox_item(
            "t1",
            "Check the board read",
            "gerdr · todo",
            I::Todo,
            T::Info,
            "3d",
        ),
    ];
    if let InboxRow::Item(line) = &mut rows[1] {
        line.buttons = vec![button("Snooze", "Ctrl+H"), button("Dismiss", "Del")];
    }
    InboxView {
        project: Some("gerdr".into()),
        all: Some(true),
        placeholder: "Filter the inbox…".into(),
        total: rows.len(),
        rows,
        selected: Some(1),
        detail: Some(InboxDetailView {
            title: "claude".into(),
            subtitle: "gerdr · blocked · Allow edit?".into(),
            icon: InboxIcon::Badge(crate::chrome::Badge {
                icon: crate::agents::icons::AgentIcon::Claude,
                dot: crate::chrome::Dot::Blocked,
            }),
            tone: InboxTone::Blocked,
            fields: vec![
                ("Status".into(), "blocked".into()),
                ("Workspace".into(), "gerdr".into()),
                ("Model".into(), "opus".into()),
            ],
            block_title: Some("Last output".into()),
            block: vec![
                "Edit src/chrome/inbox.rs".into(),
                "Do you want to make this edit?".into(),
                "❯ 1. Yes".into(),
                "  2. No".into(),
            ],
            block_tail: true,
            buttons: vec![
                button("Go to", "Enter"),
                button("Snooze", "Ctrl+H"),
                button("Tomorrow", "Ctrl+Shift+H"),
                button("Dismiss", "Del"),
            ],
        }),
        hints: vec![
            ("Enter".into(), "go to".into()),
            ("Ctrl+N".into(), "todo".into()),
            ("Esc".into(), "close".into()),
        ],
        empty: "Nothing needs you".into(),
        ..InboxView::default()
    }
}

/// The main chrome surfaces.
pub(super) fn surface_cases() -> Vec<Case> {
    vec![
        case("sidebar", |painter, theme, scale| {
            let view = SidebarView {
                workspaces: workspaces(),
                agents: agents(),
                active: Some(0),
                project: Some("aft".into()),
                header_lit: true,
                features: Vec::new(),
                // The repositories button with its badge and ↑/↓ marks.
                state: SidebarState {
                    repos_changed: 2,
                    repos_ahead: true,
                    repos_behind: true,
                    ..SidebarState::default()
                },
            };
            let buffer = painter.sidebar_view(&view, (200, 400).into(), scale, theme.palette());
            (buffer, px(200, scale))
        }),
        case("tab_strip", |painter, theme, scale| {
            let strip = (
                900,
                crate::chrome::tab_strip_height(crate::chrome::Density::Comfortable),
            )
                .into();
            let buffer = painter.tab_strip_view(&strip_view(), theme, strip, scale);
            (buffer, px(900, scale))
        }),
        case("pane_bar", |painter, theme, scale| {
            let bar = pane_bar();
            let buffer = painter.pane_bar(&bar, scale, theme.palette());
            (buffer, px(bar.rect.size.w, scale))
        }),
        case("help", |painter, theme, scale| {
            let help = help();
            let layout = painter.help_layout(&help, 800, false, scale);
            let buffer = painter.help_panel(&help, &layout, None, scale, theme.palette());
            (buffer, shadowed(layout.size.w, scale))
        }),
        case("menu", |painter, theme, scale| {
            let menu = menu();
            let (panel, _) =
                crate::chrome::menu_layout(menu.anchor, &menu.rows, (2000, 2000).into());
            let buffer = painter.menu(&menu, scale, theme.palette());
            (buffer, shadowed(panel.size.w, scale))
        }),
        case("switcher", |painter, theme, scale| {
            let buffer = painter.switcher(&switcher(), 640, scale, theme.palette());
            (buffer, shadowed(640, scale))
        }),
        case("welcome", |painter, theme, scale| {
            let buffer = painter.welcome(&welcome(), (800, 600).into(), scale, theme.palette());
            (buffer, px(800, scale))
        }),
        case("quit", |painter, theme, scale| {
            let view = quit();
            let layout = crate::chrome::quit_layout(
                (800, 600).into(),
                view.rows.len(),
                view.switch_to.is_some(),
            );
            let buffer = painter.quit_dialog(&view, (800, 600).into(), scale, theme.palette());
            (buffer, shadowed(layout.panel.size.w, scale))
        }),
        case("project_menu", |painter, theme, scale| {
            project_menu_surface(painter, &project_menu(), theme, scale)
        }),
        case("project_form", |painter, theme, scale| {
            project_menu_surface(painter, &form(), theme, scale)
        }),
        case("project_menu_id", |painter, theme, scale| {
            project_menu_surface(painter, &project_menu_id(), theme, scale)
        }),
        case("project_menu_clone", |painter, theme, scale| {
            project_menu_surface(painter, &project_menu_clone(), theme, scale)
        }),
        case("toast", |painter, theme, scale| {
            let notice = toast(None, Level::Info);
            let buffer = painter.toast(&notice, 360, false, scale, theme.palette());
            (buffer, shadowed(360, scale))
        }),
        case("agent_strip", |painter, theme, scale| {
            let buffer = painter.agent_strip_part(&crate::chrome::sidebar::StripKey {
                picks: vec![
                    crate::agents::icons::AgentIcon::Claude,
                    crate::agents::icons::AgentIcon::Codex,
                    crate::agents::icons::AgentIcon::Cursor,
                ],
                pick: Some(1),
                size: (66, 24).into(),
                theme,
                scale,
            });
            (buffer, shadowed(66, scale))
        }),
    ]
}

/// A confirm dialog for closing a working agent's pane.
pub(super) fn confirm() -> crate::chrome::ConfirmView {
    crate::chrome::ConfirmView {
        title: "Close \u{201c}claude\u{201d}?".into(),
        body: "It is working: closing its pane stops it".into(),
        go: "Close pane".into(),
        other: None,
        selected: 1,
        hover: None,
        loses: true,
    }
}

/// Finishing a feature without shipping it.
pub(super) fn confirm_finish() -> crate::chrome::ConfirmView {
    crate::chrome::ConfirmView {
        title: "Finish \u{201c}Bulk export\u{201d} without shipping?".into(),
        body: "Nothing gets pushed or merged\nfeature/bulk-export and its worktree stay\n\
               api has uncommitted changes"
            .into(),
        go: "Finish".into(),
        loses: false,
        ..confirm()
    }
}

/// Closing a feature's old agent tabs, more than it lists.
pub(super) fn confirm_old_agents() -> crate::chrome::ConfirmView {
    crate::chrome::ConfirmView {
        title: "Close 6 old agent tabs?".into(),
        body: "Their agents are done; closing the tabs ends their sessions:\n\
               claude \u{b7} Discover\nclaude \u{b7} Plan\nclaude \u{b7} Plan review\n\
               codex \u{b7} Build\nand 2 more"
            .into(),
        go: "Close tabs".into(),
        ..confirm()
    }
}

/// A third, plain button between Cancel and the one doing it.
pub(super) fn confirm_fix_agent() -> crate::chrome::ConfirmView {
    crate::chrome::ConfirmView {
        title: "Fix with a fresh agent?".into(),
        body: "The Build agent is at context 162k / 1M, past the 150k set for fixes: a fresh one starts clean"
            .into(),
        go: "Fresh agent".into(),
        other: Some("Keep this agent"),
        selected: 2,
        loses: false,
        ..confirm()
    }
}

/// The dialog checking a branch out in a new worktree, bringing the main
/// worktree's untracked files along; with `clash`, one already there.
pub(super) fn checkout(clash: bool) -> crate::chrome::CheckoutView {
    let row = |path: &str, files, link, clash| crate::chrome::CheckoutRow {
        path: path.into(),
        files,
        link,
        clash,
    };
    let rows = if clash {
        vec![
            row("dev/measure.py", 1, false, false),
            row("venv", 1, true, true),
        ]
    } else {
        vec![
            row("dev/measure_optimize_detail.py", 1, false, false),
            row("dev/measure_optimize_tree.py", 1, false, false),
            row("app/services/new/", 3, false, false),
            row("venv", 1, true, false),
        ]
    };
    crate::chrome::CheckoutView {
        branch: "feature/optimization-performance".into(),
        main: "services-api".into(),
        worktree: "services-api-perf".into(),
        rows,
        can_bring: true,
        selected: 2,
        hover: None,
    }
}

/// The sidebar with many agents, its first workspace with a blocked agent
/// and errors of its services: both pills on its header.
pub(super) fn sidebar_agents() -> SidebarView {
    let mut erring = workspaces();
    erring[0].errors = 3;
    SidebarView {
        workspaces: erring,
        agents: many_agents(),
        active: Some(0),
        project: Some("aft".into()),
        header_lit: false,
        features: Vec::new(),
        state: SidebarState::default(),
    }
}

/// Verify's checks under their Checks group: folded on the first
/// workspace (one failed), unfolded on the second (one still running).
pub(super) fn sidebar_checks() -> SidebarView {
    use crate::github::ci::CiState;
    let base = agents().remove(0).remove(0);
    let check = |command: &str, status, test| AgentView {
        key: crate::agents::AgentKey::Test(command.into()),
        kind: command.into(),
        name: None,
        status,
        test: Some(test),
        icon: crate::agents::icons::AgentIcon::Test,
        lines: Vec::new(),
        closable: true,
        check: true,
        ..base.clone()
    };
    let mut workspaces = workspaces();
    workspaces[1].checks_open = true;
    let first = vec![
        base.clone(),
        check("pytest", AgentStatus::Idle, CiState::Passed),
        check("nx lint", AgentStatus::Done, CiState::Failed),
        check("vitest", AgentStatus::Idle, CiState::Passed),
    ];
    let second = vec![
        check("cargo test", AgentStatus::Working, CiState::Running),
        check("cargo clippy", AgentStatus::Idle, CiState::Passed),
    ];
    SidebarView {
        workspaces,
        agents: vec![first, second],
        ..sidebar_agents()
    }
}

/// A header under the pointer, on its git marks: lit, as they open the
/// repositories panel.
pub(super) fn sidebar_git_marks() -> SidebarView {
    SidebarView {
        workspaces: workspaces(),
        state: SidebarState {
            rows: vec![RowState {
                hover: 16,
                git: true,
                ..RowState::default()
            }],
            ..SidebarState::default()
        },
        ..sidebar_agents()
    }
}

/// A header under the pointer, on its agent button.
pub(super) fn sidebar_hover() -> SidebarView {
    SidebarView {
        workspaces: workspaces(),
        state: SidebarState {
            rows: vec![RowState {
                hover: 16,
                agent: true,
                ..RowState::default()
            }],
            ..SidebarState::default()
        },
        ..sidebar_agents()
    }
}

/// The same, its AI button's strip of agents open, one lit, with an
/// errors pill and a worktree count it must leave in sight.
pub(super) fn sidebar_agent_strip() -> SidebarView {
    use crate::agents::icons::AgentIcon;
    let mut picking = workspaces();
    picking[0].picks = vec![
        AgentIcon::Claude,
        AgentIcon::Codex,
        AgentIcon::Cursor,
        AgentIcon::OpenCode,
    ];
    picking[0].errors = 1;
    if let Some(git) = picking[0].git.as_mut().map(Arc::make_mut) {
        git.worktrees = vec![crate::git::Worktree::default(); 2];
    }
    SidebarView {
        workspaces: picking,
        state: SidebarState {
            rows: vec![RowState {
                hover: 16,
                pick: Some(1),
                ..RowState::default()
            }],
            ..SidebarState::default()
        },
        ..sidebar_agents()
    }
}

/// The project menu with the selected project's id being changed.
pub(super) fn project_menu_id() -> ProjectMenuView {
    let mut changing = project_menu();
    if let Some(MenuEntry::Project { renaming, .. }) = changing.entries.get_mut(3) {
        *renaming = Some(crate::ui::text_field::TextField::from("gerdr-app").line());
    }
    changing.hints = vec![
        ("Enter".into(), "change id".into()),
        ("Esc".into(), "cancel".into()),
    ];
    changing
}

/// A repository in the add form's folder field: where to clone it, not
/// what it opens as.
pub(super) fn project_menu_clone() -> ProjectMenuView {
    let mut cloning = form();
    if let Some(f) = cloning.form.as_mut() {
        f.folder = "o/dev-setup".into();
        f.into = Some("~/Work".into());
        f.focus = FormField::Into;
        f.suggestions.clear();
        f.suggestion = None;
        f.error = Some((FormField::Into, "~/Work/dev-setup is there already.".into()));
    }
    cloning
}

/// The project menu showing `view`, on an 800 by 600 output.
pub(super) fn project_menu_surface(
    painter: &Painter,
    view: &ProjectMenuView,
    theme: Theme,
    scale: f64,
) -> (MemoryRenderBuffer, usize) {
    let size = (800, 600).into();
    let panel = crate::chrome::project_menu_layout(view, size).panel;
    let buffer = painter.project_menu(view, size, scale, theme.palette());
    (buffer, shadowed(panel.size.w, scale))
}

/// The surfaces the motion work added: a menu with hints, a pinned help
/// panel, a toast with a button, a tooltip, the placeholder waiting and
/// timed out, the spinner, and pane bars of each kind.
pub(super) fn overlay_cases() -> Vec<Case> {
    let mut cases = vec![
        case("full_menu", |painter, theme, scale| {
            let menu = full_menu();
            let (panel, _) =
                crate::chrome::menu_layout(menu.anchor, &menu.rows, (2000, 2000).into());
            let buffer = painter.menu(&menu, scale, theme.palette());
            (buffer, shadowed(panel.size.w, scale))
        }),
        case("help_pinned", |painter, theme, scale| {
            help_pinned(painter, None, theme, scale)
        }),
        case("toast_action", |painter, theme, scale| {
            let notice = toast(Some("Retry"), Level::Error);
            let buffer = painter.toast(&notice, 360, true, scale, theme.palette());
            (buffer, shadowed(360, scale))
        }),
        case("tooltip", |painter, theme, scale| {
            let tip = tooltip();
            let w = painter.tooltip_width(&tip, 400, scale);
            let buffer = painter.tooltip(&tip, w, scale, theme.palette());
            (buffer, shadowed(w, scale))
        }),
        case("placeholder", |painter, theme, scale| {
            let view = placeholder(false);
            let buffer = painter.placeholder(&view, None, scale, theme.palette());
            (buffer, px(view.rect.size.w, scale))
        }),
        case("placeholder_timed_out", |painter, theme, scale| {
            let view = placeholder(true);
            let retry = Some(PlaceholderButton::Retry);
            let buffer = painter.placeholder(&view, retry, scale, theme.palette());
            (buffer, px(view.rect.size.w, scale))
        }),
        case("spinner", |painter, theme, scale| {
            let buffer = painter.spinner(5, scale, theme.palette());
            (buffer, px(crate::chrome::SPINNER_SIZE, scale))
        }),
        case("blink_dot", |_, theme, scale| {
            let buffer =
                crate::chrome::blink_dot(crate::chrome::Dot::Working, scale, theme.palette());
            (buffer, px(crate::chrome::badge::DOT, scale))
        }),
    ];
    let bars: [Named<PaneBarView>; 5] = [
        ("pane_bar_web", pane_bar_web),
        ("pane_bar_waiting", pane_bar_waiting),
        ("pane_bar_unfocused", pane_bar_unfocused),
        ("pane_bar_chat", || pane_bar_chat(Standing::Working)),
        ("pane_bar_chat_yours", || pane_bar_chat(Standing::Yours)),
    ];
    for (name, bar) in bars {
        cases.push(case(name, move |painter, theme, scale| {
            let bar = bar();
            let buffer = painter.pane_bar(&bar, scale, theme.palette());
            (buffer, px(bar.rect.size.w, scale))
        }));
    }
    for (name, hover) in [
        ("help_hover_row", HelpHit::Row(0)),
        ("help_hover_key", HelpHit::Key(2, 1)),
    ] {
        cases.push(case(name, move |painter, theme, scale| {
            help_pinned(painter, Some(hover), theme, scale)
        }));
    }
    cases.push(case("switcher_hint", |painter, theme, scale| {
        let view = SwitcherView {
            hint_hover: Some(1),
            ..switcher()
        };
        let buffer = painter.switcher(&view, 640, scale, theme.palette());
        (buffer, shadowed(640, scale))
    }));
    for (name, view) in [
        ("confirm", confirm as fn() -> crate::chrome::ConfirmView),
        ("confirm_finish", confirm_finish),
        ("confirm_old_agents", confirm_old_agents),
        ("confirm_fix_agent", confirm_fix_agent),
    ] {
        cases.push(case(name, move |painter, theme, scale| {
            let size = (800, 600).into();
            let panel = crate::chrome::confirm_layout(size).panel;
            let buffer = painter.confirm_dialog(&view(), size, scale, theme.palette());
            (buffer, shadowed(panel.size.w, scale))
        }));
    }
    for (name, clash) in [("checkout", false), ("checkout_clash", true)] {
        cases.push(case(name, move |painter, theme, scale| {
            let size = (800, 600).into();
            let view = checkout(clash);
            let panel = crate::chrome::checkout_layout(size, view.rows.len()).panel;
            let buffer = painter.checkout_dialog(&view, size, scale, theme.palette());
            (buffer, shadowed(panel.size.w, scale))
        }));
    }
    cases.push(case("inbox", |painter, theme, scale| {
        let size = (1200, 760).into();
        let panel = crate::chrome::inbox_layout(&inbox(), size).panel;
        let buffer = painter.inbox(&inbox(), size, scale, theme.palette());
        (buffer, shadowed(panel.size.w, scale))
    }));
    for (name, view) in [
        ("sidebar_agents", sidebar_agents as fn() -> SidebarView),
        ("sidebar_git_marks", sidebar_git_marks),
        ("sidebar_hover", sidebar_hover),
        ("sidebar_agent_strip", sidebar_agent_strip),
        ("sidebar_checks", sidebar_checks),
    ] {
        cases.push(case(name, move |painter, theme, scale| {
            let buffer = painter.sidebar_view(&view(), (260, 520).into(), scale, theme.palette());
            (buffer, px(260, scale))
        }));
    }
    cases
}

/// The help panel pinned, `hover` under the pointer.
pub(super) fn help_pinned(
    painter: &Painter,
    hover: Option<HelpHit>,
    theme: Theme,
    scale: f64,
) -> (MemoryRenderBuffer, usize) {
    let help = help();
    let layout = painter.help_layout(&help, 800, true, scale);
    let buffer = painter.help_panel(&help, &layout, hover, scale, theme.palette());
    (buffer, shadowed(layout.size.w, scale))
}

/// The tab strip of a feature workspace, its panel tab pinned.
pub(super) fn pinned_cases() -> Vec<Case> {
    vec![case("pinned_tab_strip", |painter, theme, scale| {
        let strip = (
            900,
            crate::chrome::tab_strip_height(crate::chrome::Density::Comfortable),
        )
            .into();
        let buffer = painter.tab_strip_view(&pinned_strip_view(), theme, strip, scale);
        (buffer, px(900, scale))
    })]
}

/// The footer, its tasks panel, and the phone connections dialog.
pub(super) fn status_cases() -> Vec<Case> {
    let panels: [Named<crate::chrome::TasksView>; 2] = [
        ("tasks_panel", status_panel),
        ("phones_panel", phones_panel),
    ];
    let mut cases = vec![case("footer", |painter, theme, scale| {
        let footer = crate::chrome::status_bar_height(crate::chrome::Density::Comfortable);
        let size = (STATUS_OUTPUT.0, footer).into();
        let buffer = painter.footer(&status_footer(), size, scale, theme.palette());
        (buffer, px(STATUS_OUTPUT.0, scale))
    })];
    for (name, view) in panels {
        cases.push(case(name, move |painter, theme, scale| {
            let view = view();
            let footer = crate::chrome::status_bar_height(crate::chrome::Density::Comfortable);
            let panel = crate::chrome::tasks_layout(&view, STATUS_OUTPUT.into(), footer).panel;
            let size = STATUS_OUTPUT.into();
            let buffer = painter.tasks_panel(&view, size, footer, scale, theme.palette());
            (buffer, shadowed(panel.size.w, scale))
        }));
    }
    cases
}

/// A web page's bar, the copy button hovered.
pub(super) fn pane_bar_web() -> PaneBarView {
    let pane = Rect::new((0, 0).into(), (900, 400).into());
    let buttons = BarButtons::Web { history: true };
    PaneBarView {
        rect: crate::chrome::pane_bar_rects(pane).0,
        label: "http://localhost:3773/7a88cf7d-c216-4867/d0734377-8eac".into(),
        note: None,
        status: BarStatus::Idle,
        can_restart: true,
        can_back: true,
        buttons,
        zoom: Some(false),
        hover: Some(BarButton::CopyUrl),
        ..pane_bar()
    }
}

/// A stage agent's terminal, waiting for its prompt, with its Chat button.
pub(super) fn pane_bar_waiting() -> PaneBarView {
    let pane = Rect::new((0, 0).into(), (900, 400).into());
    let buttons = BarButtons::Agent {
        chat: false,
        waiting: true,
    };
    PaneBarView {
        rect: crate::chrome::pane_bar_rects(pane).0,
        label: "claude --add-dir /d/my-feature".into(),
        note: Some("waiting for its prompt"),
        status: BarStatus::Running,
        can_restart: false,
        can_stop: true,
        buttons,
        zoom: Some(false),
        hover: None,
        ..pane_bar()
    }
}

/// An agent's bar over its chat: the chat's name, where its agent stands,
/// and room for its turn's clock while it works.
pub(super) fn pane_bar_chat(standing: Standing) -> PaneBarView {
    let pane = Rect::new((0, 0).into(), (900, 400).into());
    let status = match standing {
        Standing::Working => BarStatus::Running,
        _ => BarStatus::Agent(AgentStatus::Blocked),
    };
    PaneBarView {
        rect: crate::chrome::pane_bar_rects(pane).0,
        label: "claude · Retry the upload · shop".into(),
        note: None,
        status,
        can_restart: false,
        can_stop: true,
        buttons: BarButtons::Agent {
            chat: true,
            waiting: false,
        },
        zoom: Some(false),
        hover: None,
        standing: Some(standing),
        since: Some(1_000),
        ..pane_bar()
    }
}

/// A terminal's bar whose pane hasn't the focus, something running in it.
pub(super) fn pane_bar_unfocused() -> PaneBarView {
    PaneBarView {
        note: None,
        status: BarStatus::Working,
        can_stop: true,
        zoom: Some(false),
        focused: false,
        hover: None,
        ..pane_bar()
    }
}

/// A footer and its tasks panel with a task of each kind.
pub(super) fn status_tasks() -> Vec<crate::chrome::TaskView> {
    let task =
        |title: &str, chip: &str, detail: &str, dot, buttons: &[&str]| crate::chrome::TaskView {
            title: title.into(),
            chip: chip.into(),
            detail: detail.into(),
            dot,
            buttons: buttons.iter().map(|b| (*b).to_owned()).collect(),
        };
    vec![
        task(
            "Cursor kept running for aft",
            "Cursor · aft",
            "Its windows come back when the project opens again",
            crate::chrome::Dot::Done,
            &["Stop"],
        ),
        task(
            "Git: fetch in gerdr",
            "gerdr: fetch",
            "/home/me/gerdr/.git",
            crate::chrome::Dot::Working,
            &["Repositories"],
        ),
        task(
            "Agents paused",
            "2 agents paused",
            "Stopped where they were until resumed",
            crate::chrome::Dot::Blocked,
            &["Resume"],
        ),
    ]
}

pub(super) fn status_footer() -> crate::chrome::FooterView {
    crate::chrome::FooterView {
        tasks: status_tasks(),
        hover: Some(crate::chrome::FooterHit::Task(0)),
    }
}

pub(super) fn status_panel() -> crate::chrome::TasksView {
    crate::chrome::TasksView {
        title: "Background tasks",
        rows: status_tasks(),
        first: 0,
        selected: Some(0),
        button: 0,
        hover: Some(crate::chrome::TasksHit::Button(0, 1)),
        hints: [
            ("Up / Down", "move"),
            ("Tab", "next button"),
            ("Enter", "open"),
            ("Esc", "close"),
        ]
        .map(|(k, a)| (k.to_owned(), a.to_owned()))
        .into(),
    }
}

/// The Phone connections dialog: the server under its unit, a phone
/// connected, one seen an hour ago with notifications, one blocked.
pub(super) fn phones_panel() -> crate::chrome::TasksView {
    use crate::phone::devices::{Device, Seen, Server};
    let now = 1_000_000;
    let device = |ip: &str, name: &str, ago: u64, blocked| Device {
        ip: ip.into(),
        name: name.into(),
        login: "me@example.com".into(),
        first: 0,
        last: now - ago,
        blocked,
    };
    let seen = Seen {
        server: Some(Server {
            pid: 1,
            port: 8390,
            since: now - 7500,
        }),
        in_unit: true,
        unit: true,
        devices: vec![
            device("100.88.1.2", "pixel-8", 3600, false),
            device("100.88.1.3", "iphone-15", 2, false),
            device("100.88.1.4", "old-tablet", 86_400 * 3, true),
        ],
        error: None,
        notified: vec!["100.88.1.2".into()],
    };
    crate::chrome::TasksView {
        title: "Phone connections",
        rows: seen
            .rows(now)
            .iter()
            .map(crate::ui::tasks::Task::view)
            .collect(),
        first: 0,
        selected: Some(2),
        button: 0,
        hover: Some(crate::chrome::TasksHit::Button(1, 0)),
        hints: [
            ("Up / Down", "move"),
            ("Tab", "next button"),
            ("Enter", "block"),
            ("Esc", "close"),
        ]
        .map(|(k, a)| (k.to_owned(), a.to_owned()))
        .into(),
    }
}

/// A feature workspace's tab strip: its panel tab first and shown, with
/// no "×", then the usual tabs.
pub(super) fn pinned_strip_view() -> TabStripView {
    let mut tabs = tabs();
    tabs.insert(
        0,
        TabView {
            title: "Feature".into(),
            pinned: true,
            stage: Some("Code review"),
            ..Default::default()
        },
    );
    TabStripView::plain(tabs, 0, false, ThemeMode::System)
}

pub(super) const STATUS_OUTPUT: (i32, i32) = (1200, 700);
