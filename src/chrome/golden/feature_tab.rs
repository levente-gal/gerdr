//! The feature tab's fixtures, one per stage and state, and its cases.

use super::*;

/// How high the feature tab is painted. The widths it is painted at show
/// the chips row under 870, no activity column under 1180, and all three
/// columns.
pub(super) const TAB_HEIGHT: i32 = 900;

pub(super) fn tab_line(text: &str, tone: crate::chrome::CheckTone) -> crate::chrome::CheckLine {
    crate::chrome::CheckLine {
        text: text.into(),
        tone,
    }
}

/// A feature's tab with Build current and running: claude at work with
/// the last three lines of its pane, three of five milestones done by
/// name, three repositories (shared not touched), the two touched with
/// the lines they change.
pub(in crate::chrome) fn feature_tab() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ActivityRow, ButtonStyle, CheckTone, Dot, FeatureRepoRow, FeatureTabView, NodeMark,
        PageButton, PageSection, RailNode, StagePage, TabArea,
    };
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let rail = Stage::ALL
        .iter()
        .enumerate()
        .map(|(i, stage)| RailNode {
            label: stage.label().into(),
            line: match i {
                0 => "2h ago".into(),
                1 => "1h ago".into(),
                2 => "skipped".into(),
                3 => "working 14m".into(),
                _ => String::new(),
            },
            mark: match i {
                0..=2 => NodeMark::Done,
                3 => NodeMark::Current,
                _ => NodeMark::Later,
            },
            selected: i == 3,
            agent: match i {
                0 => Some((AgentIcon::Cursor, "grok-4.7".into())),
                1 => Some((
                    AgentIcon::Claude,
                    "a-model-name-too-wide-for-its-slot-here".into(),
                )),
                _ => None,
            },
        })
        .collect();
    let stat = |files, added, removed| Stat {
        files,
        added,
        removed,
    };
    let repo = |name: &str,
                line: &str,
                touched: bool,
                button: Option<&'static str>,
                stat: Option<Stat>| FeatureRepoRow {
        name: name.into(),
        line: line.into(),
        kind: match touched {
            true => crate::chrome::RepoKind::Active,
            false => crate::chrome::RepoKind::Context,
        },
        group: None,
        busy: false,
        buttons: button.into_iter().collect(),
        remove: true,
        stat,
    };
    let activity = [
        ("Build started by you", "14m ago", CheckTone::Note),
        ("plan.md approved", "1h ago", CheckTone::Ready),
        (
            "brief.md reviewed, with two comments sent to the agent",
            "2h ago",
            CheckTone::Ready,
        ),
        (
            "Verify failed and sent it back to Build (run / 21)",
            "3h ago",
            CheckTone::Blocker,
        ),
        ("Feature created", "3h ago", CheckTone::Note),
    ]
    .map(|(what, ago, tone)| ActivityRow {
        what: what.into(),
        ago: ago.into(),
        tone,
    });
    let hints = [
        ("Left / Right", "stage"),
        ("Enter", "mark done"),
        ("Tab", "repositories"),
        ("F1", "keys"),
    ];
    FeatureTabView {
        review_page: false,
        review_switch: None,
        test_strip: None,
        review_keys: false,
        title: "Bulk export of invoices".into(),
        sub: "bulk-export \u{b7} ~/Work/aft/.features/bulk-export \u{b7} started 3h ago".into(),
        which: Some((0, 2)),
        remove: "Abandon\u{2026}",
        rail,
        back: None,
        repos: vec![
            repo(
                "api",
                "feature/bulk-export",
                true,
                None,
                Some(stat(14, 212, 38)),
            ),
            repo(
                "web",
                "feature/bulk-export",
                true,
                None,
                Some(stat(1, 96, 4)),
            ),
            repo("shared", "context at dev", false, Some("Feature"), None),
        ],
        repos_error: None,
        repo: 0,
        focus: TabArea::Stages,
        expanded: false,
        more: 2,
        picked: None,
        repo_notes: Vec::new(),
        page: StagePage {
            primary: None,
            menu: Vec::new(),
            title: "Build".into(),
            about: Stage::Build.about().into(),
            status: Some(tab_line("claude is working in tab 2", CheckTone::Note)),
            buttons: vec![
                PageButton {
                    label: "Mark done".into(),
                    style: ButtonStyle::Primary,
                },
                PageButton {
                    label: "Show agent".into(),
                    style: ButtonStyle::Plain,
                },
                PageButton {
                    label: "Restart".into(),
                    style: ButtonStyle::Quiet,
                },
            ],
            sections: vec![
                PageSection::Agent {
                    research: None,
                    stage: crate::feature::Stage::Build,
                    icon: AgentIcon::Claude,
                    name: "claude".into(),
                    dot: Dot::Working,
                    status: "working \u{b7} tab 2".into(),
                    tail: vec![
                        "\u{203a} Editing api/src/export/csv.rs".into(),
                        "\u{203a} cargo test export:: (12 passed)".into(),
                        "\u{203a} Reading web/src/export/Dialog.tsx".into(),
                    ],
                    buttons: vec![1, 2],
                    picks: Vec::new(),
                    model: None,
                    effort: None,
                    waits: false,
                },
                PageSection::Lines {
                    label: "Fix round".into(),
                    lines: Vec::new(),
                },
                round_card(
                    1,
                    Dot::Working,
                    (
                        "2 findings \u{b7} making fixes \u{b7} 1 of 2 made",
                        CheckTone::Note,
                    ),
                    "asked by AI review 30m ago \u{b7} made by the Build agent (Claude Code) \u{b7} \
                     fixes went 20m ago \u{b7} context 312k / 1M",
                    &[
                        (true, "r1-1: Export drops the last row"),
                        (false, "r1-2: Long jobs lose their progress"),
                    ],
                    true,
                ),
                PageSection::Milestones {
                    label: "Build".into(),
                    state: None,
                    done: 3,
                    total: 5,
                    items: [
                        (true, "Export query + streaming CSV \u{b7} 96k tokens"),
                        (true, "Background job + progress \u{b7} 74k tokens"),
                        (true, "Download endpoint \u{b7} 41k tokens"),
                        (false, "Web: export dialog"),
                        (false, "Email when ready"),
                    ]
                    .map(|(d, t)| (d, t.to_owned()))
                    .into(),
                    running: vec![3, 4],
                    buttons: Vec::new(),
                },
            ],
        },
        activity: activity.into(),
        running: Vec::new(),
        running_more: 0,
        scroll: [0.0; 3],
        hover: None,
        hints: hints.map(|(k, a)| (k.to_owned(), a.to_owned())).into(),
        marks: Default::default(),
        searchable: true,
        search: None,
    }
}

/// `view` with stage `i` the selected one.
pub(super) fn select_node(view: &mut crate::chrome::FeatureTabView, i: usize) {
    for (j, node) in view.rail.iter_mut().enumerate() {
        node.selected = i == j;
    }
}

/// `view` at stage `current`: the ones before it done, it marked `mark`.
pub(super) fn at_stage(
    view: &mut crate::chrome::FeatureTabView,
    current: usize,
    mark: crate::chrome::NodeMark,
    line: &str,
) {
    use crate::chrome::NodeMark;
    for (j, node) in view.rail.iter_mut().enumerate() {
        node.mark = match j {
            j if j < current => NodeMark::Done,
            j if j == current => mark,
            _ => NodeMark::Later,
        };
        node.line = match j {
            j if j < current => "1h ago".into(),
            j if j == current => line.into(),
            _ => String::new(),
        };
    }
    select_node(view, current);
}

/// Plan written and waiting for review: the planner idle.
pub(super) fn feature_tab_plan_ready() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, NodeMark, PageButton, PageSection, StagePage,
    };
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab();
    at_stage(&mut view, 1, NodeMark::Waiting, "ready for review");
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Plan".into(),
        about: Stage::Plan.about().into(),
        status: Some(tab_line("plan.md is ready for review", CheckTone::Blocker)),
        buttons: vec![
            button("Review", ButtonStyle::Primary),
            button("Show agent", ButtonStyle::Plain),
            button("Approve", ButtonStyle::Plain),
        ],
        sections: vec![
            PageSection::Agent {
                research: None,
                stage: crate::feature::Stage::Plan,
                icon: AgentIcon::Codex,
                name: "codex".into(),
                dot: Dot::Idle,
                status: "your turn \u{b7} tab 2".into(),
                tail: Vec::new(),
                buttons: vec![1],
                picks: Vec::new(),
                model: None,
                effort: None,
                waits: false,
            },
            PageSection::File {
                name: "plan.md".into(),
                state: tab_line("ready for review", CheckTone::Blocker),
                buttons: vec![0, 2],
            },
        ],
    };
    view
}

/// A brief as a file's page shows it, every kind of block in it.
pub(super) fn doc_blocks() -> Vec<crate::text::markdown::DocBlock> {
    use crate::text::markdown::{Align, DocBlock, ItemMark, Styled, blocks};
    // Markdown's words with their runs: bold, code and links.
    let styled = |md: &str| match blocks(md).remove(0) {
        DocBlock::Para(text) => text,
        _ => Styled::from(md),
    };
    let item = |depth, mark, text: &str| DocBlock::Item {
        depth,
        mark,
        text: styled(text),
    };
    vec![
        DocBlock::Heading {
            level: 1,
            text: "Log in with a password".into(),
        },
        DocBlock::Para(styled(
            "People sign in with an email and a **password**, and stay signed in. A wrong \
             password says so, without saying which of the two it was: `POST /login` \
             answers 401, as [the spec](https://example.com/spec) has it.",
        )),
        DocBlock::Heading {
            level: 2,
            text: "What it does".into(),
        },
        item(
            0,
            ItemMark::Bullet,
            "After five tries the account waits a minute, and says for how long.",
        ),
        item(
            1,
            ItemMark::Bullet,
            "The wait is per account, not per address.",
        ),
        item(
            0,
            ItemMark::Number(2),
            "A reset link goes to the email, and works once.",
        ),
        item(0, ItemMark::Task(true), "Sessions last thirty days."),
        item(
            0,
            ItemMark::Task(false),
            "See https://example.com/a-link-too-long-to-fit-on-any-line-of-this-column-so-it-breaks-where-it-must-to-keep-all-of-it",
        ),
        DocBlock::Quote {
            alert: None,
            blocks: vec![DocBlock::Para(
                "Nobody asked for a second factor yet, and this doesn't add one.".into(),
            )],
        },
    ]
    .into_iter()
    .chain(blocks(
        "### Not now\n\nA *remember me* box ~~for each device~~ waits for a brief of its own.\n\n\
         > [!WARNING]\n> Tries count **per account**: one guessing at many accounts isn't slowed.\n\n\
         1. Reset the tries:\n\n   ```sh\n   gerdr-auth reset a@b.c\n   ```\n",
    ))
    .chain([
        crate::text::markdown::code_block(
            Some("rust"),
            vec![
                "// Too many tries: wait.".into(),
                "fn login(email: &str) -> Result<Token, Error> {".into(),
                "    let tries = TRIES.get(email).unwrap_or(0);".into(),
                "    check(\"a@b.c\", 401)".into(),
                "}".into(),
            ],
        ),
        DocBlock::Table {
            align: vec![Align::Left, Align::Right],
            rows: vec![
            vec!["Case".into(), "Reply".into()],
            vec!["Wrong password".into(), "401".into()],
            vec![
                "Too many tries, a while after the last one".into(),
                "429".into(),
            ],
        ],
        },
        DocBlock::Rule,
        DocBlock::Note("Too big to show here: use Review".into()),
    ])
    .collect()
}

/// Discover's brief ready: the page reads it, a button reviews it.
pub(super) fn feature_tab_discover_brief() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, NodeMark, PageButton, PageSection, StagePage,
    };
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab();
    at_stage(&mut view, 0, NodeMark::Waiting, "ready for review");
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Discover".into(),
        about: Stage::Discover.about().into(),
        status: Some(tab_line("brief.md is ready for review", CheckTone::Blocker)),
        buttons: vec![
            PageButton {
                label: "Review".into(),
                style: ButtonStyle::Primary,
            },
            PageButton {
                label: "Show agent".into(),
                style: ButtonStyle::Plain,
            },
            PageButton {
                label: "Approve".into(),
                style: ButtonStyle::Plain,
            },
        ],
        sections: vec![
            PageSection::Agent {
                research: None,
                stage: crate::feature::Stage::Discover,
                icon: AgentIcon::Claude,
                name: "claude".into(),
                dot: Dot::Idle,
                status: "your turn \u{b7} tab 2".into(),
                tail: Vec::new(),
                buttons: vec![1],
                picks: Vec::new(),
                model: None,
                effort: None,
                waits: false,
            },
            PageSection::File {
                name: "brief.md".into(),
                state: tab_line("ready for review", CheckTone::Blocker),
                buttons: vec![0, 2],
            },
            PageSection::Doc {
                name: "brief.md".into(),
                blocks: std::sync::Arc::new(doc_blocks()),
                here: false,
            },
        ],
    };
    view
}

/// Discover's brief ready with its decision log: a card of its own, with
/// Open.
pub(super) fn feature_tab_discover_decisions() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, PageButton, PageSection};
    let mut view = feature_tab_discover_brief();
    view.page.buttons.insert(
        2,
        PageButton {
            label: "Open".into(),
            style: ButtonStyle::Plain,
        },
    );
    let sections = &mut view.page.sections;
    if let Some(PageSection::File { buttons, .. }) = sections.get_mut(1) {
        *buttons = vec![0, 3];
    }
    sections.insert(
        2,
        PageSection::File {
            name: "decisions.md".into(),
            state: tab_line("4 decisions", CheckTone::Note),
            buttons: vec![2],
        },
    );
    view
}

/// Discover's page with its research: one running, one answered, one
/// stopped, one waiting its turn, each a card under the agent's.
pub(super) fn feature_tab_discover_research() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, Dot, PageButton, PageSection};
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab_discover_decisions();
    let first = view.page.buttons.len();
    for label in ["Show agent", "Open", "Run again"] {
        view.page.buttons.push(PageButton {
            label: label.into(),
            style: ButtonStyle::Plain,
        });
    }
    let card = |id: u32, icon, dot, status: &str, buttons: Vec<usize>, waits| PageSection::Agent {
        research: Some(id),
        stage: Stage::Discover,
        icon,
        name: format!("Research R{id}"),
        dot,
        status: status.into(),
        tail: Vec::new(),
        buttons,
        picks: Vec::new(),
        model: None,
        effort: None,
        waits,
    };
    let cards = [
        card(
            1,
            AgentIcon::Claude,
            Dot::Working,
            "Does the Stripe invoices API page its results? \u{b7} working \u{b7} started 2m ago",
            vec![first],
            false,
        ),
        card(
            2,
            AgentIcon::Claude,
            Dot::Done,
            "Which CSV dialect does the accountant's tool read? \u{b7} answered 1m ago",
            vec![first + 1],
            false,
        ),
        card(
            3,
            AgentIcon::Claude,
            Dot::Failed,
            "Can exports run in the background? \u{b7} stopped \u{b7} its tab closed",
            vec![first + 2],
            false,
        ),
        card(
            4,
            AgentIcon::from_agent(""),
            Dot::Unknown,
            "Is there a rate limit on exports? \u{b7} waits its turn",
            Vec::new(),
            false,
        ),
    ];
    view.page.sections.splice(1..1, cards);
    view
}

/// A plan too long for its column, scrolled.
pub(super) fn feature_tab_plan_long() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, NodeMark, PageSection, TabColumn};
    let mut view = feature_tab_plan_ready();
    at_stage(&mut view, 1, NodeMark::Waiting, "ready for review");
    let blocks = (0..12).flat_map(|_| doc_blocks()).collect();
    view.page.sections.push(PageSection::Doc {
        name: "plan.md".into(),
        blocks: std::sync::Arc::new(blocks),
        here: false,
    });
    view.page.status = Some(tab_line("plan.md is ready for review", CheckTone::Blocker));
    view.scroll[TabColumn::Page as usize] = 300.0;
    view
}

/// Plan done, its agent's tab closed: its chat a button away.
pub(super) fn feature_tab_resume() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, NodeMark, PageButton, PageSection, StagePage,
    };
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab();
    select_node(&mut view, 1);
    view.rail[1].mark = NodeMark::Done;
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Plan".into(),
        about: Stage::Plan.about().into(),
        status: Some(tab_line("Done 2h ago by you", CheckTone::Ready)),
        buttons: vec![
            PageButton {
                label: "Reopen".into(),
                style: ButtonStyle::Plain,
            },
            PageButton {
                label: "Resume agent".into(),
                style: ButtonStyle::Plain,
            },
        ],
        sections: vec![PageSection::Agent {
            research: None,
            stage: crate::feature::Stage::Plan,
            icon: AgentIcon::Claude,
            name: "claude".into(),
            dot: Dot::Done,
            status: "started 2h ago".into(),
            tail: Vec::new(),
            buttons: vec![1],
            picks: Vec::new(),
            model: None,
            effort: None,
            waits: false,
        }],
    };
    view
}

/// Verify failed: two checks fail, fixes to plan.
pub(super) fn feature_tab_verify_failed() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 4, NodeMark::Current, "failed");
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Verify".into(),
        about: Stage::Verify.about().into(),
        status: Some(tab_line("2 of 5 checks failed", CheckTone::Blocker)),
        buttons: vec![
            PageButton {
                label: "Plan fixes".into(),
                style: ButtonStyle::Primary,
            },
            PageButton {
                label: "Run again".into(),
                style: ButtonStyle::Plain,
            },
            PageButton {
                label: "Evidence".into(),
                style: ButtonStyle::Plain,
            },
        ],
        sections: vec![PageSection::Lines {
            label: "Checks".into(),
            lines: vec![
                tab_line("cargo build passed", CheckTone::Ready),
                tab_line("cargo clippy passed", CheckTone::Ready),
                tab_line(
                    "cargo test failed: export::csv::streams_large_files panicked at \
                     'assertion failed: rows == 10000', api/src/export/csv.rs:212",
                    CheckTone::Blocker,
                ),
                tab_line(
                    "pnpm test failed: Dialog.test.tsx (1 of 14)",
                    CheckTone::Blocker,
                ),
                tab_line("pnpm lint passed", CheckTone::Ready),
            ],
        }],
    };
    view
}

/// Verify failed by a check that passed the run before: what changed since
/// broke it. Its fixes are planned first all the same.
pub(super) fn feature_tab_verify_regressed() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, PageSection};
    let mut view = feature_tab_verify_failed();
    view.page.status = Some(tab_line(
        "failed: api: `cargo test` exited with 101; it passed before the last change",
        CheckTone::Blocker,
    ));
    view.page.buttons = verify_failed_buttons(1);
    view.page.sections = vec![PageSection::Lines {
        label: "Checks".into(),
        lines: vec![
            tab_line("cargo build passed", CheckTone::Ready),
            tab_line(
                "cargo test failed: export::csv::streams_large_files: no method named \
                 `stream` found for struct `Export`, api/src/export/csv.rs:212",
                CheckTone::Blocker,
            ),
            tab_line("pnpm lint passed", CheckTone::Ready),
        ],
    }];
    view
}

/// Verify failed by the machine, not the code: a full disk. No fixes are
/// planned, Run failed is what comes next.
pub(super) fn feature_tab_verify_machine() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, PageSection};
    let mut view = feature_tab_verify_failed();
    view.page.status = Some(tab_line(
        "failed because of the machine, not its code: Disk quota exceeded; run the \
         failed checks again",
        CheckTone::Blocker,
    ));
    view.page.buttons = verify_failed_buttons(2);
    view.page.sections = vec![PageSection::Lines {
        label: "Checks".into(),
        lines: vec![
            tab_line("cargo build passed", CheckTone::Ready),
            tab_line(
                "pytest failed: OSError: [Errno 122] Disk quota exceeded",
                CheckTone::Blocker,
            ),
            tab_line("pnpm lint passed", CheckTone::Ready),
        ],
    }];
    view
}

/// The buttons of Verify's page after a failure, `primary` the one Enter
/// presses, in the order the page lists them.
pub(super) fn verify_failed_buttons(primary: usize) -> Vec<crate::chrome::PageButton> {
    use crate::chrome::{ButtonStyle, PageButton};
    let labels = [
        "Make fixes",
        "Plan fixes",
        "Run failed",
        "Run checks",
        "Evidence",
    ];
    (labels.into_iter().enumerate())
        .map(|(i, label)| PageButton {
            label: label.into(),
            style: match i == primary {
                true => ButtonStyle::Primary,
                false => ButtonStyle::Plain,
            },
        })
        .collect()
}

/// Verify with its checks running: Stop all at the title's right, and only
/// what works during a run beside it.
pub(super) fn feature_tab_verify_running() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 4, NodeMark::Current, "running");
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Verify".into(),
        about: Stage::Verify.about().into(),
        status: Some(tab_line(
            "Verifying \u{201c}Export\u{201d}",
            CheckTone::Note,
        )),
        buttons: vec![
            button("Stop all", ButtonStyle::Plain),
            button("Evidence", ButtonStyle::Plain),
            button("Setup log", ButtonStyle::Quiet),
            button("Commands\u{2026}", ButtonStyle::Quiet),
        ],
        sections: vec![PageSection::Lines {
            label: "Checks \u{b7} 1 passed \u{b7} 2 running".into(),
            lines: Vec::new(),
        }],
    };
    // The checks and the code graph run, shown under the rail.
    let row = |word, what: &str, steps, took: &str, buttons, node| crate::chrome::RunningRow {
        word,
        what: what.into(),
        steps,
        took: took.into(),
        buttons,
        node,
    };
    view.running = vec![
        row("checks", "", Some((1, 3)), "0:41", vec!["Stop"], Some(4)),
        row("code graph", "", None, "0:07", Vec::new(), None),
    ];
    view
}

/// `view` with the flow back at Build from stage `from`: what was done from
/// Build on ran once.
pub(super) fn turned_back(view: &mut crate::chrome::FeatureTabView, from: usize) {
    use crate::chrome::NodeMark;
    for node in &mut view.rail[3..] {
        if node.mark == NodeMark::Done {
            node.mark = NodeMark::Ran;
        }
    }
    view.back = Some(crate::chrome::RailBack { from, to: 3 });
}

/// A fix plan from Verify's failures, ready to review.
pub(super) fn feature_tab_fix_plan() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection};
    let mut view = feature_tab_verify_failed();
    at_stage(&mut view, 4, NodeMark::Waiting, "fix plan ready");
    turned_back(&mut view, 4);
    view.page.buttons = vec![
        PageButton {
            label: "Review".into(),
            style: ButtonStyle::Primary,
        },
        PageButton {
            label: "Make fixes".into(),
            style: ButtonStyle::Plain,
        },
        PageButton {
            label: "Drop plan\u{2026}".into(),
            style: ButtonStyle::Quiet,
        },
        PageButton {
            label: "Run again".into(),
            style: ButtonStyle::Plain,
        },
    ];
    view.page.sections.insert(
        0,
        PageSection::File {
            name: "Fix plan".into(),
            state: tab_line("Verify failures \u{b7} fix plan ready", CheckTone::Blocker),
            buttons: vec![0, 1, 2],
        },
    );
    view
}

/// Build's page after Verify's failures came back to it twice, and a setup.
pub(super) fn feature_tab_verify_fixes() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, Dot, PageSection, RoundAsked};
    let mut view = feature_tab();
    for section in &mut view.page.sections {
        match section {
            PageSection::Lines { label, .. } if label == "Fix round" => {
                *label = "Fix rounds \u{b7} 2".into();
            }
            PageSection::Round(card) if card.label == fix_label(1) => {
                card.dot = Dot::Done;
                card.state = tab_line("2 of 2 made", CheckTone::Ready);
                card.meta =
                    "asked by Verify 2h ago \u{b7} made by the Build agent (Cursor) \u{b7} \
                             run 2 failed 2h ago \u{b7} finished 1h ago \u{b7} run 3 failed"
                        .into();
                card.open = false;
            }
            _ => {}
        }
    }
    let PageSection::Round(newest) = round_card(
        2,
        Dot::Working,
        (
            "Verify's failures \u{b7} making fixes \u{b7} 1 of 3 made",
            CheckTone::Note,
        ),
        "asked by Verify 12m ago \u{b7} made by the Build agent (Claude Code) \u{b7} \
         run 3 failed 12m ago \u{b7} fixes went 8m ago",
        &[
            (true, "Export streams its rows"),
            (false, "api: `cargo test export::` passes"),
            (false, "web: `npm run lint` passes"),
        ],
        true,
    ) else {
        unreachable!()
    };
    let asked = |title: &str, note: &str| RoundAsked {
        id: String::new(),
        title: title.into(),
        note: note.into(),
        now: Some(tab_line("being fixed", CheckTone::Note)),
    };
    let newest = crate::chrome::RoundCard {
        asked: vec![
            asked(
                "api: `cargo test export::` exited with 101",
                "error[E0599]: no method named `stream` found for struct `Export` in the current scope, which is long enough to reach the side of the page at the narrow width",
            ),
            asked("web: `npm run lint` exited with 2", ""),
        ],
        ..newest
    };
    view.page.sections.insert(2, PageSection::Round(newest));
    view.page.sections.push(PageSection::Lines {
        label: "Setup".into(),
        lines: vec![
            tab_line("copied api: .env", CheckTone::Note),
            tab_line("ran web: npm ci", CheckTone::Note),
        ],
    });
    view
}

/// Build's page with Code review's round open: its plan waits, so nothing is
/// in the build log yet, and another round is still being planned above it.
pub(super) fn feature_tab_open_round() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, Dot, PageSection};
    let mut view = feature_tab();
    for section in &mut view.page.sections {
        match section {
            PageSection::Lines { label, .. } if label == "Fix round" => {
                *label = "Fix rounds \u{b7} 3".into();
            }
            PageSection::Round(card) if card.label == fix_label(1) => {
                card.dot = Dot::Done;
                card.state = tab_line("2 of 2 made", CheckTone::Ready);
                card.open = false;
            }
            _ => {}
        }
    }
    view.page.sections.insert(
        2,
        round_card(
            3,
            Dot::Working,
            (
                "manual test failures \u{b7} planning fixes",
                CheckTone::Note,
            ),
            "asked by Manual test 2m ago",
            &[],
            true,
        ),
    );
    view.page.sections.insert(
        3,
        round_card(
            2,
            Dot::Idle,
            ("review comments \u{b7} fix plan ready", CheckTone::Blocker),
            "asked by Code review 20m ago \u{b7} plan written 5m ago",
            &[
                (false, "api/src/export/csv.rs:32-38"),
                (false, "All the fixes of the plan"),
            ],
            false,
        ),
    );
    view
}

/// Ship current, blocked by what isn't committed and a branch behind.
pub(super) fn feature_tab_ship_blocked() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 8, NodeMark::Current, "blocked");
    view.repos[1].line = "feature/bulk-export \u{b7} push not guarded: hooks path is set".into();
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Ship".into(),
        about: Stage::Ship.about().into(),
        status: None,
        buttons: vec![
            PageButton {
                label: "Ship\u{2026}".into(),
                style: ButtonStyle::Off,
            },
            PageButton {
                label: "Check again".into(),
                style: ButtonStyle::Quiet,
            },
        ],
        sections: vec![
            PageSection::Lines {
                label: "Ship check".into(),
                lines: vec![
                    tab_line("api has changes not committed", CheckTone::Blocker),
                    tab_line("web is 3 commits behind dev", CheckTone::Blocker),
                ],
            },
            PageSection::Toolbar {
                groups: vec![(String::new(), vec![1])],
            },
            PageSection::ShipGroup(ship_blocked(ship_group(
                "api \u{b7} 4 commits \u{b7} +120 \u{2212}8 \u{b7} into main",
                1,
                0,
                None,
                vec![
                    ship_row(1, "Push feature/bulk-export to origin", None, false),
                    ship_row(
                        2,
                        "Merge into main in ~/code/api",
                        Some(("api's main worktree is on dev: switch it to main", true)),
                        true,
                    ),
                    ship_row(3, "Push main to origin", None, false),
                ],
            ))),
            PageSection::ShipGroup(ship_afterwards(4, false)),
        ],
    };
    view
}

/// The Ship page while its first check runs: a card for each repository,
/// its dot blinking, until what the check found takes its place.
pub(super) fn feature_tab_ship_checking() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, NodeMark, PageButton, PageSection, StagePage,
    };
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 8, NodeMark::Current, "checking");
    let card = |head: &str| {
        PageSection::ShipGroup(crate::chrome::ShipGroup {
            head: head.into(),
            caption: false,
            card: Some(crate::chrome::ShipCard {
                dot: Dot::Working,
                state: tab_line("checking\u{2026}", CheckTone::Note),
                meta: "reading its git status and fetching origin".into(),
                base: None,
                ci: None,
                buttons: Vec::new(),
            }),
            route: None,
            note: None,
            steps: Vec::new(),
            selected: None,
        })
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Ship".into(),
        about: Stage::Ship.about().into(),
        status: None,
        buttons: vec![
            PageButton {
                label: "Ship\u{2026}".into(),
                style: ButtonStyle::Off,
            },
            PageButton {
                label: "Check again".into(),
                style: ButtonStyle::Quiet,
            },
        ],
        sections: vec![
            PageSection::Lines {
                label: "Ship check".into(),
                lines: vec![tab_line(
                    "Checking the worktrees and fetching origin\u{2026}",
                    CheckTone::Note,
                )],
            },
            PageSection::Toolbar {
                groups: vec![(String::new(), vec![1])],
            },
            card("api"),
            card("web"),
        ],
    };
    view
}

/// A repository's card on the Ship page, `head` its name then what it
/// holds: `row` its choice's row, `on` its way, if any.
pub(super) fn ship_group(
    head: &str,
    on: usize,
    row: usize,
    note: Option<&str>,
    steps: Vec<crate::chrome::ShipStepRow>,
) -> crate::chrome::ShipGroup {
    use crate::chrome::{CheckTone, Dot};
    let (name, meta) = head.split_once(" \u{b7} ").unwrap_or((head, ""));
    let left = steps.iter().filter(|s| s.ticked && !s.done).count();
    let state = match left {
        0 => tab_line("stays as it is", CheckTone::Note),
        1 => tab_line("1 step to run", CheckTone::Note),
        n => tab_line(&format!("{n} steps to run"), CheckTone::Note),
    };
    crate::chrome::ShipGroup {
        head: name.into(),
        caption: false,
        card: Some(crate::chrome::ShipCard {
            dot: Dot::Idle,
            state,
            meta: meta.into(),
            base: None,
            ci: None,
            buttons: Vec::new(),
        }),
        route: Some(crate::chrome::ShipRouteRow { row, on }),
        note: note.map(str::to_owned),
        steps,
        selected: None,
    }
}

/// `group` held up by a step that can't run.
pub(super) fn ship_blocked(mut group: crate::chrome::ShipGroup) -> crate::chrome::ShipGroup {
    if let Some(card) = group.card.as_mut() {
        card.dot = crate::chrome::Dot::Blocked;
        card.state = tab_line("can't run yet", crate::chrome::CheckTone::Blocker);
    }
    group
}

/// A step of a Ship card that ran, `when` it did.
pub(super) fn ship_ran(label: &str, when: &str) -> crate::chrome::ShipStepRow {
    crate::chrome::ShipStepRow {
        row: 0,
        label: label.into(),
        detail: Some(tab_line(when, crate::chrome::CheckTone::Note)),
        ticked: true,
        off: false,
        done: true,
        bare: false,
        button: None,
    }
}

/// A tick box of the Ship page: `detail` says what goes under it and whether
/// that is why it can't run.
pub(super) fn ship_row(
    row: usize,
    label: &str,
    detail: Option<(&str, bool)>,
    ticked: bool,
) -> crate::chrome::ShipStepRow {
    use crate::chrome::CheckTone;
    let tone = |blocks| match blocks {
        true => CheckTone::Blocker,
        false => CheckTone::Note,
    };
    crate::chrome::ShipStepRow {
        row,
        label: label.into(),
        detail: detail.map(|(text, blocks)| tab_line(text, tone(blocks))),
        ticked,
        off: detail.is_some_and(|(_, blocks)| blocks),
        done: false,
        bare: false,
        button: None,
    }
}

/// What follows shipping, from row `row` on; `removable`: all of it merges.
pub(super) fn ship_afterwards(row: usize, removable: bool) -> crate::chrome::ShipGroup {
    let mut remove = ship_row(
        row,
        "Remove the worktree and branch",
        (!removable).then_some(("Only when every repository merges into its base", false)),
        false,
    );
    remove.off = !removable;
    crate::chrome::ShipGroup {
        head: "Afterwards".into(),
        caption: true,
        card: None,
        route: None,
        note: None,
        steps: vec![remove],
        selected: None,
    }
}

/// Ship with three repositories going three ways, the keyboard on a tick box
/// and the pointer on a choice.
pub(super) fn feature_tab_ship_routes() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 8, NodeMark::Current, "ready to ship");
    let mut api = ship_group(
        "api \u{b7} 12 commits \u{b7} +420 \u{2212}80 \u{b7} into main",
        0,
        0,
        None,
        vec![
            ship_row(1, "Push feature/bulk-export to origin", None, true),
            ship_row(2, "Open a pull request into main", None, false),
        ],
    );
    api.selected = Some(3);
    let mut web = ship_group(
        "web \u{b7} 3 commits \u{b7} +40 \u{2212}2 \u{b7} into dev",
        1,
        3,
        None,
        vec![
            ship_row(4, "Push feature/bulk-export to origin", None, true),
            ship_row(
                5,
                "Merge into dev in ~/code/web",
                Some(("Squash; you edit its message when you ship", false)),
                true,
            ),
            ship_row(6, "Push dev to origin", None, true),
        ],
    );
    web.selected = Some(3);
    let mut docs = ship_group(
        "docs \u{b7} 1 commit \u{b7} +4 \u{2212}0 \u{b7} into main",
        2,
        7,
        Some("Nothing gets pushed or merged"),
        Vec::new(),
    );
    docs.selected = Some(3);
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Ship".into(),
        about: Stage::Ship.about().into(),
        status: None,
        buttons: vec![
            PageButton {
                label: "Ship\u{2026}".into(),
                style: ButtonStyle::Primary,
            },
            PageButton {
                label: "Start over\u{2026}".into(),
                style: ButtonStyle::Quiet,
            },
        ],
        sections: vec![
            PageSection::Lines {
                label: "Ship check".into(),
                lines: vec![
                    tab_line("Ready to ship", CheckTone::Ready),
                    tab_line("lib has no commits: left out", CheckTone::Note),
                ],
            },
            PageSection::ShipGroup(api),
            PageSection::ShipGroup(web),
            PageSection::ShipGroup(docs),
            PageSection::ShipGroup(ship_afterwards(8, false)),
        ],
    };
    view.hover = Some(crate::chrome::FeatureTabHit::ShipRoute(3, 2));
    view
}

/// Ship with no step ticked: it finishes, the pointer on a tick box.
pub(super) fn feature_tab_ship_finish() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 8, NodeMark::Current, "nothing ticked");
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Ship".into(),
        about: Stage::Ship.about().into(),
        status: None,
        buttons: vec![PageButton {
            label: "Finish\u{2026}".into(),
            style: ButtonStyle::Primary,
        }],
        sections: vec![
            PageSection::Lines {
                label: "Ship check".into(),
                lines: vec![tab_line(
                    "No step ticked: Finish ends it without shipping",
                    CheckTone::Note,
                )],
            },
            PageSection::ShipGroup(ship_group(
                "api \u{b7} 12 commits \u{b7} +420 \u{2212}80 \u{b7} into main",
                0,
                0,
                None,
                vec![
                    ship_row(1, "Push feature/bulk-export to origin", None, false),
                    ship_row(2, "Open a pull request into main", None, false),
                ],
            )),
            PageSection::ShipGroup(ship_afterwards(3, false)),
        ],
    };
    view.hover = Some(crate::chrome::FeatureTabHit::ShipRow(1));
    view
}

/// A pull request's review at Ship with a repository of its own: what the
/// review posts, then what Ship runs: its fixes pushed to the pull request's
/// branch and its merge on GitHub, ticked, waiting on its checks; then "Your
/// changes", aft-backend to push under the pull request's branch and to open
/// its own pull request (ADR 0032).
pub(super) fn feature_tab_ship_review_own() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 8, NodeMark::Current, "4 steps to ship");
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    let caption = |head: &str, steps| crate::chrome::ShipGroup {
        head: head.into(),
        caption: true,
        card: None,
        route: None,
        note: None,
        steps,
        selected: None,
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Ship".into(),
        about: Stage::Ship.about().into(),
        status: None,
        buttons: vec![
            button("Ship\u{2026}", ButtonStyle::Primary),
            button("Comment\u{2026}", ButtonStyle::Plain),
            button("Approve\u{2026}", ButtonStyle::Plain),
            button("Request changes\u{2026}", ButtonStyle::Plain),
            button("Edit text", ButtonStyle::Quiet),
        ],
        sections: vec![
            PageSection::Lines {
                label: "To post".into(),
                lines: vec![tab_line(
                    "src/bands.ts:42 \u{b7} Guard the empty range",
                    CheckTone::Note,
                )],
            },
            PageSection::Toolbar {
                groups: vec![(String::new(), vec![1, 2, 3, 4])],
            },
            PageSection::Lines {
                label: "Ship check".into(),
                lines: vec![tab_line("Ready to ship", CheckTone::Ready)],
            },
            PageSection::ShipGroup(caption(
                "Pull requests",
                vec![
                    ship_row(
                        0,
                        "Push the fixes of #516 to tideform-confidence-bands",
                        None,
                        true,
                    ),
                    ship_row(
                        1,
                        "Merge #516 into dev on GitHub",
                        Some((
                            "After the push: its checks run again first if GitHub asks for them",
                            false,
                        )),
                        true,
                    ),
                ],
            )),
            PageSection::ShipGroup(caption("Your changes", Vec::new())),
            PageSection::ShipGroup(ship_group(
                "aft-backend \u{b7} 2 commits \u{b7} +38 \u{2212}112 \u{b7} into dev",
                0,
                2,
                None,
                vec![
                    ship_row(3, "Push tideform-confidence-bands to origin", None, true),
                    ship_row(4, "Open a pull request into dev", None, true),
                ],
            )),
        ],
    };
    view
}

/// The recap of a feature made in two days, its summary written.
pub(super) fn recap() -> crate::chrome::RecapCard {
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    crate::chrome::RecapCard {
        summary: vec![
            "Invoices can now be exported in bulk: pick a date range and a format, and \
             the export runs in the background, with a link mailed once it is ready."
                .into(),
            "The export job reuses the PDF renderer; CSV goes through a new streaming \
             writer so large ranges stay within memory."
                .into(),
        ],
        summary_note: Some("Goes in the pull requests and the squash's message".into()),
        figures: vec![
            pair("2d 4h", "start to ship"),
            pair("15", "commits"),
            pair("+460 \u{2212}82", "lines"),
            pair("31", "files"),
            pair("2", "repositories"),
            pair("14", "agent runs"),
            pair("3", "fix rounds"),
        ],
        stages: vec![
            pair(
                "Discover",
                "Claude Code opus-4 \u{b7} 2 drafts \u{b7} took 40m",
            ),
            pair("Plan", "Claude Code opus-4 \u{b7} took 1h 5m"),
            pair(
                "Plan review",
                "Codex gpt-5 \u{b7} 6 suggestions \u{b7} 4 taken \u{b7} took 20m",
            ),
            pair("Build", "Cursor \u{b7} 3 runs \u{b7} took 9h 30m"),
            pair(
                "Verify",
                "12 of 12 checks passed \u{b7} 4 runs \u{b7} took 2h",
            ),
            pair(
                "AI review",
                "Codex gpt-5 \u{b7} 9 findings \u{b7} 7 fixed \u{b7} 2 dismissed \u{b7} took 3h",
            ),
            pair("Code review", "1 round of comments \u{b7} took 1d 2h"),
            pair("Manual test", "8 of 8 criteria passed \u{b7} took 4h"),
        ],
        lines: Vec::new(),
        buttons: vec![3, 4],
    }
}

/// A shipped feature that can ship more: api's pull request open, web
/// merged with its base yet to push, and what ran in the Ship log.
pub(super) fn feature_tab_ship_live() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, NodeMark, PageButton, PageSection, StagePage,
    };
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 8, NodeMark::Done, "2h ago");
    let mut api = ship_group(
        "api \u{b7} 12 commits \u{b7} +420 \u{2212}80 \u{b7} into main",
        0,
        0,
        None,
        vec![
            ship_ran(
                "Pushed feature/bulk-export to origin",
                "2h ago \u{b7} 3f9c2a1",
            ),
            ship_ran(
                "Opened a pull request into main",
                "2h ago \u{b7} api/pull/10",
            ),
        ],
    );
    api.steps[0].button = Some(5);
    api.steps[1].button = Some(6);
    let card = api.card.as_mut().unwrap();
    card.dot = Dot::Done;
    card.state = tab_line("pull request open", CheckTone::Ready);
    card.buttons = vec![1];
    let mut web = ship_group(
        "web \u{b7} 3 commits \u{b7} +40 \u{2212}2 \u{b7} into dev",
        1,
        0,
        None,
        vec![
            ship_ran("Merged into dev", "2h ago"),
            ship_row(1, "Push dev to origin", None, true),
        ],
    );
    web.route = None;
    web.steps[0].button = Some(7);
    web.card.as_mut().unwrap().state = tab_line("merged into dev: push it", CheckTone::Note);
    web.selected = Some(1);
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Ship".into(),
        about: Stage::Ship.about().into(),
        status: Some(tab_line("Done 2h ago by gerdr", CheckTone::Ready)),
        buttons: vec![
            PageButton {
                label: "Ship 1 step\u{2026}".into(),
                style: ButtonStyle::Primary,
            },
            PageButton {
                label: "Open PR".into(),
                style: ButtonStyle::Plain,
            },
            PageButton {
                label: "Reopen".into(),
                style: ButtonStyle::Plain,
            },
            PageButton {
                label: "Edit".into(),
                style: ButtonStyle::Quiet,
            },
            PageButton {
                label: "Write again".into(),
                style: ButtonStyle::Quiet,
            },
            PageButton {
                label: "Undo\u{2026}".into(),
                style: ButtonStyle::Quiet,
            },
            PageButton {
                label: "Undo\u{2026}".into(),
                style: ButtonStyle::Quiet,
            },
            PageButton {
                label: "Undo\u{2026}".into(),
                style: ButtonStyle::Quiet,
            },
        ],
        sections: vec![
            PageSection::Lines {
                label: "Ship check".into(),
                lines: vec![tab_line("Shipped: 1 step ticked to run", CheckTone::Ready)],
            },
            PageSection::Recap(recap()),
            PageSection::ShipGroup(api),
            PageSection::ShipGroup(web),
            PageSection::Lines {
                label: "Ship log".into(),
                lines: vec![
                    tab_line("2h ago \u{b7} web: squashed into dev", CheckTone::Note),
                    tab_line(
                        "2h ago \u{b7} api: opened a pull request \u{b7} api/pull/10",
                        CheckTone::Note,
                    ),
                    tab_line(
                        "2h ago \u{b7} api: pushed feature/bulk-export \u{b7} 3f9c2a1",
                        CheckTone::Note,
                    ),
                ],
            },
        ],
    };
    view
}

/// `feature_tab_ship_live` with its recap folded away: its cards, their
/// Undo buttons, and the Ship log in view.
pub(super) fn feature_tab_ship_cards() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, PageButton, PageSection};
    let mut view = feature_tab_ship_live();
    (view.page.sections).retain(|s| !matches!(s, PageSection::Recap(_)));
    // Its base moved on since the pull request opened.
    let at = view.page.buttons.len();
    for (label, style) in [
        ("Merge main in\u{2026}", ButtonStyle::Quiet),
        ("Rebase\u{2026}", ButtonStyle::Quiet),
        ("Merge main into all\u{2026}", ButtonStyle::Plain),
    ] {
        view.page.buttons.push(PageButton {
            label: label.into(),
            style,
        });
    }
    if let Some(PageSection::ShipGroup(api)) = view.page.sections.get_mut(1)
        && let Some(card) = api.card.as_mut()
    {
        card.base = Some(tab_line(
            "origin/main has 3 new commits \u{b7} merges cleanly",
            CheckTone::Note,
        ));
        card.buttons = vec![at, at + 1, 1];
    }
    // Every repository's at once, under the Ship check.
    view.page.sections.insert(
        1,
        PageSection::Toolbar {
            groups: vec![(String::new(), vec![at + 2])],
        },
    );
    view
}

/// `feature_tab_ship_cards` once its workspace closed after shipping and
/// its worktrees were removed and restored: what followed, with the Undo
/// bringing the workspace's tabs back, and in the Ship log.
pub(super) fn feature_tab_ship_after() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, PageButton, PageSection, ShipGroup};
    let mut view = feature_tab_ship_cards();
    let at = view.page.buttons.len();
    view.page.buttons.push(PageButton {
        label: "Undo".into(),
        style: ButtonStyle::Quiet,
    });
    let mut closed = ship_ran("Closed the workspace", "2h ago");
    closed.button = Some(at);
    let removed = ship_ran(
        "Removed the worktrees and branches",
        "2h ago \u{b7} restored 5m ago",
    );
    let group = ShipGroup {
        head: "Afterwards".into(),
        caption: true,
        card: None,
        route: None,
        note: None,
        steps: vec![closed, removed],
        selected: None,
    };
    let log = (view.page.sections.iter())
        .position(|s| matches!(s, PageSection::Lines { label, .. } if label == "Ship log"));
    let log = log.unwrap_or(view.page.sections.len());
    view.page
        .sections
        .insert(log, PageSection::ShipGroup(group));
    if let Some(PageSection::Lines { lines, .. }) = view.page.sections.get_mut(log + 1) {
        lines.insert(
            0,
            tab_line(
                "2h ago \u{b7} removed the worktrees \u{b7} undone 5m ago",
                CheckTone::Note,
            ),
        );
        lines.insert(
            1,
            tab_line("2h ago \u{b7} closed the workspace", CheckTone::Note),
        );
    }
    view
}

/// `feature_tab_ship_cards` with api's base conflicting: the agent's two
/// ways to take that on, for api on its card and for all under the Ship
/// check.
pub(super) fn feature_tab_ship_conflicts() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, PageButton, PageSection};
    let mut view = feature_tab_ship_cards();
    let at = view.page.buttons.len() - 3;
    view.page.buttons[at].label = "Fix".into();
    view.page.buttons[at + 1].label = "Plan".into();
    view.page.buttons[at + 2].label = "Resolve all with agent".into();
    view.page.buttons.push(PageButton {
        label: "Plan resolution of all".into(),
        style: ButtonStyle::Plain,
    });
    if let Some(PageSection::Toolbar { groups }) = view.page.sections.get_mut(1) {
        groups[0].1.push(at + 3);
    }
    if let Some(PageSection::ShipGroup(api)) = view.page.sections.get_mut(2)
        && let Some(card) = api.card.as_mut()
    {
        card.base = Some(tab_line(
            "origin/main has 4 new commits \u{b7} conflicts in src/export.rs, src/routes.rs",
            CheckTone::Blocker,
        ));
    }
    view
}

/// `feature_tab_ship_live` with checks failing on api's pull request: what
/// failed, and the ways to fix them or run them again.
pub(super) fn feature_tab_ship_ci() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, Dot, PageButton, PageSection};
    let mut view = feature_tab_ship_live();
    (view.page.sections).retain(|s| !matches!(s, PageSection::Recap(_)));
    let at = view.page.buttons.len();
    for (label, style) in [
        ("Fix CI", ButtonStyle::Primary),
        ("Plan CI fixes", ButtonStyle::Quiet),
        ("Rerun failed", ButtonStyle::Plain),
    ] {
        view.page.buttons.push(PageButton {
            label: label.into(),
            style,
        });
    }
    if let Some(PageSection::ShipGroup(api)) = view.page.sections.get_mut(1)
        && let Some(card) = api.card.as_mut()
    {
        card.dot = Dot::Failed;
        card.state = tab_line(
            "pull request open \u{b7} 2 checks failed",
            CheckTone::Failed,
        );
        card.ci = Some(tab_line(
            "failed: test (ubuntu-latest), clippy",
            CheckTone::Failed,
        ));
        card.buttons = vec![at, at + 1, at + 2, 1];
    }
    view
}

/// `feature_tab_ship_live` once web's dev was pushed and its CI failed:
/// the Base CI lines, and running what failed again.
pub(super) fn feature_tab_ship_base_ci() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, Dot, PageButton, PageSection};
    let mut view = feature_tab_ship_live();
    (view.page.sections).retain(|s| !matches!(s, PageSection::Recap(_)));
    let at = view.page.buttons.len();
    view.page.buttons.push(PageButton {
        label: "Rerun failed".into(),
        style: ButtonStyle::Plain,
    });
    let web = (view.page.sections.iter())
        .position(|s| matches!(s, PageSection::ShipGroup(g) if g.head.starts_with("web")));
    let web = web.unwrap_or(view.page.sections.len() - 1);
    if let Some(PageSection::ShipGroup(group)) = view.page.sections.get_mut(web) {
        group.steps[1] = ship_ran("Pushed dev to origin", "5m ago \u{b7} 9e1f0c2");
        group.selected = None;
        if let Some(card) = group.card.as_mut() {
            card.dot = Dot::Done;
            card.state = tab_line("merged into dev", CheckTone::Ready);
        }
    }
    let lines = vec![
        tab_line(
            "web: dev at 9e1f0c2 \u{b7} failed: e2e (chromium), typecheck",
            CheckTone::Failed,
        ),
        tab_line(
            "api: main at 3f9c2a1 \u{b7} 4 checks passed",
            CheckTone::Ready,
        ),
    ];
    view.page.sections.insert(
        web + 1,
        PageSection::Lines {
            label: "Base CI".into(),
            lines,
        },
    );
    view.page.sections.insert(
        web + 2,
        PageSection::Toolbar {
            groups: vec![(String::new(), vec![at])],
        },
    );
    view
}

/// `feature_tab_ship_live` once shipping stopped: why, its fix buttons,
/// and web merged into dev here only, its push unticked.
pub(super) fn feature_tab_ship_stopped() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, Dot, PageButton, PageSection};
    let mut view = feature_tab_ship_live();
    (view.page.sections).retain(|s| !matches!(s, PageSection::Recap(_)));
    let at = view.page.buttons.len();
    for (label, style) in [
        ("Plan fix", ButtonStyle::Primary),
        ("Fix directly", ButtonStyle::Plain),
        ("Push dev\u{2026}", ButtonStyle::Primary),
    ] {
        view.page.buttons.push(PageButton {
            label: label.into(),
            style,
        });
    }
    let web = (view.page.sections.iter())
        .position(|s| matches!(s, PageSection::ShipGroup(g) if g.head.starts_with("web")));
    let web = web.unwrap_or(view.page.sections.len() - 1);
    if let Some(PageSection::ShipGroup(group)) = view.page.sections.get_mut(web)
        && let Some(card) = group.card.as_mut()
    {
        card.dot = Dot::Blocked;
        card.state = tab_line(
            "merged into dev here only: not on origin",
            CheckTone::Blocker,
        );
        card.buttons = vec![at + 2];
    }
    let lines = vec![
        tab_line(
            "Couldn't push dev of api: husky - pre-push hook exited with code 1 \u{b7} 2m ago",
            CheckTone::Failed,
        ),
        tab_line(
            "A hook refused the code: the Build agent fixes it, then Verify and the reviews run again",
            CheckTone::Note,
        ),
    ];
    view.page.sections.insert(
        1,
        PageSection::Lines {
            label: "Shipping stopped".into(),
            lines,
        },
    );
    view.page.sections.insert(
        2,
        PageSection::Toolbar {
            groups: vec![(String::new(), vec![at, at + 1])],
        },
    );
    view
}

/// A done feature, Ship's page shown read-only, with its pull requests.
pub(super) fn feature_tab_approved() -> crate::chrome::FeatureTabView {
    feature_tab_brief(false)
}

/// The same brief once the plan is written: it only goes on.
pub(super) fn feature_tab_locked() -> crate::chrome::FeatureTabView {
    feature_tab_brief(true)
}

/// Discover's page with the brief approved, `locked` by the plan or not.
pub(super) fn feature_tab_brief(locked: bool) -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 1, NodeMark::Current, "not started");
    select_node(&mut view, 0);
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    let mut buttons = vec![button("Go to Plan", ButtonStyle::Primary)];
    if !locked {
        buttons.push(button("Reopen", ButtonStyle::Plain));
    }
    buttons.push(button("Open", ButtonStyle::Plain));
    let (status, state) = match locked {
        true => (
            "Done 1h ago by you \u{b7} locked: Plan has plan.md",
            "approved \u{b7} locked",
        ),
        false => ("Done 1h ago by you", "approved"),
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Discover".into(),
        about: Stage::Discover.about().into(),
        status: Some(tab_line(status, CheckTone::Ready)),
        buttons,
        sections: vec![
            PageSection::File {
                name: "brief.md".into(),
                state: tab_line(state, CheckTone::Ready),
                buttons: match locked {
                    true => vec![1],
                    false => vec![2],
                },
            },
            PageSection::Doc {
                name: "brief.md".into(),
                blocks: std::sync::Arc::new(doc_blocks()),
                here: false,
            },
        ],
    };
    let mut hints = vec![("Left / Right", "stage"), ("Enter", "go to Plan")];
    if !locked {
        hints.push(("Ctrl+Shift+Enter", "reopen"));
    }
    hints.extend([("Tab", "repositories"), ("F1", "keys")]);
    view.hints = (hints.iter())
        .map(|(k, a)| ((*k).to_owned(), (*a).to_owned()))
        .collect();
    view
}

/// Plan at work with its file written: starting it over frees the brief.
pub(super) fn feature_tab_start_over() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 1, NodeMark::Waiting, "ready for review");
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Plan".into(),
        about: Stage::Plan.about().into(),
        status: Some(tab_line("plan.md is ready for review", CheckTone::Blocker)),
        buttons: vec![
            button("Review", ButtonStyle::Primary),
            button("Restart", ButtonStyle::Quiet),
            button("Start over\u{2026}", ButtonStyle::Quiet),
        ],
        sections: vec![
            PageSection::Agent {
                research: None,
                stage: crate::feature::Stage::Plan,
                icon: crate::agents::icons::AgentIcon::Claude,
                name: "claude".into(),
                dot: crate::chrome::Dot::Idle,
                status: "your turn \u{b7} tab 2".into(),
                tail: Vec::new(),
                buttons: vec![1],
                picks: Vec::new(),
                model: None,
                effort: None,
                waits: false,
            },
            PageSection::File {
                name: "plan.md".into(),
                state: tab_line("ready for review", CheckTone::Blocker),
                buttons: vec![0],
            },
            PageSection::Doc {
                name: "plan.md".into(),
                blocks: std::sync::Arc::new(doc_blocks()),
                here: false,
            },
        ],
    };
    let hints = [
        ("Left / Right", "stage"),
        ("Enter", "review"),
        ("Tab", "repositories"),
        ("F1", "keys"),
    ];
    view.hints = (hints.iter())
        .map(|(k, a)| ((*k).to_owned(), (*a).to_owned()))
        .collect();
    view
}

pub(super) fn feature_tab_done() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, NodeMark, PageButton, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    for node in &mut view.rail {
        node.mark = NodeMark::Done;
        node.line = "2h ago".into();
    }
    view.rail[4].mark = NodeMark::Stale;
    view.rail[4].line = "code changed".into();
    select_node(&mut view, 8);
    for (i, repo) in ["api", "web"].into_iter().enumerate() {
        let row = &mut view.repos[i];
        row.line = format!("PR {repo}/pull/1{i}");
        row.buttons = vec!["Open PR"];
    }
    view.sub = format!("done \u{b7} {}", view.sub);
    view.remove = "Remove worktree and branch";
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Ship".into(),
        about: Stage::Ship.about().into(),
        status: Some(tab_line("Done 2h ago by you", CheckTone::Ready)),
        buttons: vec![PageButton {
            label: "Reopen".into(),
            style: ButtonStyle::Plain,
        }],
        sections: vec![PageSection::Lines {
            label: "Pull requests".into(),
            lines: vec![
                tab_line("api/pull/10 open, 2 checks passed", CheckTone::Ready),
                tab_line("web/pull/11 open, review requested", CheckTone::Note),
            ],
        }],
    };
    view
}

/// Code review current: the rail over all else, its review painted apart
/// (`inline_review_view`), the rail with no focus as the review has the keys.
pub(super) fn feature_tab_review_page() -> crate::chrome::FeatureTabView {
    let mut view = feature_tab();
    at_stage(&mut view, 6, crate::chrome::NodeMark::Waiting, "to review");
    select_node(&mut view, 6);
    view.review_page = true;
    view.review_keys = true;
    view.hints.clear();
    // Its page's bar says the stage, as `features::stage_page` titles it.
    "Code review".clone_into(&mut view.page.title);
    view
}

/// Code review's switch and its figures, in the given view.
pub(super) fn review_switch(view: crate::chrome::ReviewView) -> crate::chrome::ReviewSwitch {
    crate::chrome::ReviewSwitch {
        view,
        files: Some(crate::chrome::ReviewFiles {
            viewed: 3,
            total: 8,
            changed: 1,
        }),
        fixes: "1 of 2 made".into(),
        next: None,
        buttons: Vec::new(),
        picks: Vec::new(),
        model: None,
        effort: None,
    }
}

/// Code review's actions on its line: Add comment… lit, Make fixes greyed
/// with Plan fixes, Plan fixes and Approve in `plan` and `approve`, Approve
/// held up by `why`.
pub(super) fn review_buttons(
    plan: crate::chrome::ButtonStyle,
    approve: crate::chrome::ButtonStyle,
    why: Option<&str>,
) -> Vec<crate::chrome::ReviewButton> {
    use crate::chrome::{ButtonStyle, ReposButton as B, ReviewButton};
    let button = |button: B, style, key: &str, disabled: Option<&str>| ReviewButton {
        button,
        label: button.label().into(),
        style,
        key: key.into(),
        disabled: disabled.map(Into::into),
    };
    let plan_why = (plan == ButtonStyle::Off).then_some("Add a comment first");
    let make = match plan {
        ButtonStyle::Off => ButtonStyle::Off,
        _ => ButtonStyle::Plain,
    };
    vec![
        button(B::AddComment, ButtonStyle::Plain, "Shift+C", None),
        button(B::MakeFixes, make, "Ctrl+Alt+Enter", plan_why),
        button(B::PlanFixes, plan, "Ctrl+Shift+Enter", plan_why),
        button(B::Approve, approve, "Ctrl+Enter", why),
    ]
}

/// Code review's page on its code: the switch over the review, files left
/// and Approve held up.
pub(super) fn feature_tab_review_code() -> crate::chrome::FeatureTabView {
    use crate::chrome::ButtonStyle;
    let mut view = feature_tab_review_page();
    let mut switch = review_switch(crate::chrome::ReviewView::Code);
    switch.next = Some((
        "5 of 8 files left \u{b7} 1 changed since viewed".into(),
        false,
    ));
    let why = Some("5 files not viewed: api/src/a.rs, api/src/b.rs, web/c.ts, …");
    switch.buttons = review_buttons(ButtonStyle::Off, ButtonStyle::Off, why);
    // The agent fixes go to, on the bar by the buttons.
    switch.picks = ["Claude Code", "Cursor"]
        .iter()
        .enumerate()
        .map(|(i, name)| crate::chrome::AgentChip {
            icon: crate::agents::icons::AgentIcon::from_agent(name),
            name: (*name).into(),
            lit: i == 0,
            off: false,
        })
        .collect();
    switch.model = Some("Model: default".into());
    view.review_switch = Some(switch);
    view
}

/// Code review's page with every file viewed and nothing holding it up:
/// Approve is the one to press.
pub(super) fn feature_tab_review_ready() -> crate::chrome::FeatureTabView {
    use crate::chrome::ButtonStyle;
    let mut view = feature_tab_review_page();
    let mut switch = review_switch(crate::chrome::ReviewView::Code);
    switch.files = Some(crate::chrome::ReviewFiles {
        viewed: 8,
        total: 8,
        changed: 0,
    });
    let next = "All 8 files viewed \u{b7} Approve to go on to Manual test";
    switch.next = Some((next.into(), true));
    switch.buttons = review_buttons(ButtonStyle::Off, ButtonStyle::Primary, None);
    view.review_switch = Some(switch);
    view
}

/// Code review's page once it is done: the review as it was worked, only to
/// read, with Go to Manual test and Reopen on its line.
pub(super) fn feature_tab_review_done() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, ReposButton as B, ReviewButton};
    let mut view = feature_tab_review_page();
    at_stage(&mut view, 7, crate::chrome::NodeMark::Waiting, "to test");
    select_node(&mut view, 6);
    let mut switch = review_switch(crate::chrome::ReviewView::Code);
    switch.files = Some(crate::chrome::ReviewFiles {
        viewed: 8,
        total: 8,
        changed: 0,
    });
    switch.fixes = "none".into();
    let next = "Approved \u{b7} only to read: Reopen to change it";
    switch.next = Some((next.into(), true));
    let button = |button: B, label: &str, style, key: &str| ReviewButton {
        button,
        label: label.into(),
        style,
        key: key.into(),
        disabled: None,
    };
    switch.buttons = vec![
        button(
            B::GoOn,
            "Go to Manual test",
            ButtonStyle::Primary,
            "Ctrl+Enter",
        ),
        button(B::Reopen, "Reopen", ButtonStyle::Plain, "Ctrl+Shift+Enter"),
    ];
    view.review_switch = Some(switch);
    view
}

/// Code review's page on its fixes: the plan's card, the comments as cards, an
/// earlier round folded, and the plan to read.
pub(super) fn feature_tab_review_fixes() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CardStripe, CheckTone, FindingCard, FindingTag, NodeMark, PageButton,
        PageSection, StagePage,
    };
    let mut view = feature_tab();
    at_stage(&mut view, 6, NodeMark::Waiting, "3 of 8 files");
    select_node(&mut view, 6);
    view.review_switch = Some(review_switch(crate::chrome::ReviewView::Fixes));
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    let card = |state: &str, place: &str, title: &str, made, stripe, buttons: Vec<usize>| {
        PageSection::Finding(FindingCard {
            sheet: None,
            tag: FindingTag::Yours,
            title: title.into(),
            state: state.into(),
            item: None,
            place: place.into(),
            body: String::new(),
            preview: Vec::new(),
            fix: String::new(),
            note: String::new(),
            comment: String::new(),
            comment_buttons: Vec::new(),
            head: 0,
            made,
            settled: None,
            collapsed: false,
            folds: false,
            stripe,
            field: None,
            field_hint: "",
            clock: String::new(),
            selected: false,
            buttons,
        })
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Code review".into(),
        about: "Read the change and comment on it".into(),
        status: None,
        buttons: vec![
            button("Review", ButtonStyle::Primary),
            button("Make fixes", ButtonStyle::Plain),
            button("Drop plan\u{2026}", ButtonStyle::Quiet),
            button("Edit\u{2026}", ButtonStyle::Plain),
            button("Delete", ButtonStyle::Plain),
            button("Show in diff", ButtonStyle::Quiet),
            button("Show in diff", ButtonStyle::Quiet),
            button("Show in diff", ButtonStyle::Quiet),
            button("Show", ButtonStyle::Plain),
        ],
        sections: vec![
            PageSection::Lines {
                label: "Fix rounds \u{b7} 2".into(),
                lines: Vec::new(),
            },
            PageSection::Round(crate::chrome::RoundCard {
                label: fix_label(2),
                dot: crate::chrome::Dot::Idle,
                state: tab_line("review comments \u{b7} fix plan ready", CheckTone::Blocker),
                meta: "asked by Code review 6m ago \u{b7} plan written 2m ago".into(),
                asked: vec![
                    crate::chrome::RoundAsked {
                        id: "C1".into(),
                        title: "src/login.rs:12".into(),
                        note: "Rename this to say it retries".into(),
                        now: None,
                    },
                    crate::chrome::RoundAsked {
                        id: "C2".into(),
                        title: "src/retry.rs:40".into(),
                        note: "Add a test for the last attempt".into(),
                        now: None,
                    },
                ],
                of: crate::chrome::RoundOf::Fixes,
                fixes: Vec::new(),
                running: Vec::new(),
                changed: Vec::new(),
                groups: Vec::new(),
                open: true,
                nested: false,
                buttons: vec![0, 1, 2],
            }),
            PageSection::Round(crate::chrome::RoundCard {
                label: fix_label(1),
                dot: crate::chrome::Dot::Done,
                state: tab_line("2 of 2 made", CheckTone::Ready),
                meta: "asked by Code review 1h ago \u{b7} made by the Build agent (Claude Code) \
                       \u{b7} finished 40m ago"
                    .into(),
                asked: Vec::new(),
                of: crate::chrome::RoundOf::Fixes,
                fixes: Vec::new(),
                running: Vec::new(),
                changed: Vec::new(),
                groups: Vec::new(),
                open: false,
                nested: false,
                buttons: vec![8],
            }),
            PageSection::Lines {
                label: "Comments \u{b7} 1 of 2 made".into(),
                lines: Vec::new(),
            },
            card(
                "goes with the fixes",
                "src/new.rs:3",
                "This should say what it waits for",
                false,
                None,
                vec![3, 4, 5],
            ),
            card(
                crate::feature::review_import::sent_word(false, true),
                "C1 \u{b7} src/login.rs:12",
                "Rename this to say it retries",
                false,
                Some(CardStripe::Sent),
                vec![6],
            ),
            card(
                "fix made",
                "C2 \u{b7} src/retry.rs:40",
                "Add a test for the last attempt",
                true,
                Some(CardStripe::Sent),
                vec![7],
            ),
            PageSection::Doc {
                name: "fix-plan.md".into(),
                blocks: std::sync::Arc::new(crate::text::markdown::blocks(
                    "## Fixes\n\n### C1: Rename the loop\n\nIts name hides that it retries.\n\n\
                     ### C2: Test the last attempt\n\nNothing checks the limit.\n",
                )),
                here: false,
            },
        ],
    };
    view
}

/// Build current, a later stage's page picked: no buttons.
pub(super) fn feature_tab_later() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, PageSection, StagePage};
    use crate::feature::Stage;
    let mut view = feature_tab();
    select_node(&mut view, 6);
    view.hover = Some(crate::chrome::FeatureTabHit::Node(7));
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Code review".into(),
        about: Stage::CodeReview.about().into(),
        status: None,
        buttons: Vec::new(),
        sections: vec![PageSection::Lines {
            label: String::new(),
            lines: vec![tab_line("Comes after AI review", CheckTone::Note)],
        }],
    };
    view
}

/// The chips of an agent card: Claude Code, Cursor, which `lit`, and
/// whether Claude Code built the code.
pub(super) fn agent_chips(lit: usize, off: bool) -> Vec<crate::chrome::AgentChip> {
    ["Claude Code", "Cursor"]
        .iter()
        .enumerate()
        .map(|(i, name)| crate::chrome::AgentChip {
            icon: crate::agents::icons::AgentIcon::from_agent(name),
            name: (*name).into(),
            lit: i == lit,
            off: off && i == 0,
        })
        .collect()
}

/// AI review not reached yet: only the chips, the builder's off.
pub(super) fn feature_tab_picks_later() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, Dot, PageSection, StagePage};
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab();
    select_node(&mut view, 5);
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "AI review".into(),
        about: Stage::AiReview.about().into(),
        status: Some(tab_line("Comes after Verify", CheckTone::Note)),
        buttons: Vec::new(),
        sections: vec![PageSection::Agent {
            research: None,
            stage: crate::feature::Stage::AiReview,
            icon: AgentIcon::Generic,
            name: String::new(),
            dot: Dot::Unknown,
            status: String::new(),
            tail: Vec::new(),
            buttons: Vec::new(),
            picks: agent_chips(1, true),
            model: None,
            effort: None,
            waits: false,
        }],
    };
    view
}

/// Build running with claude, Cursor picked for its restart, the pointer
/// on Claude Code's chip.
pub(super) fn feature_tab_picks_running() -> crate::chrome::FeatureTabView {
    use crate::chrome::PageSection;
    let mut view = feature_tab();
    for section in &mut view.page.sections {
        if let PageSection::Agent { picks, .. } = section {
            *picks = agent_chips(1, false);
        }
    }
    if let Some(restart) = (view.page.buttons.iter_mut()).find(|b| b.label == "Restart") {
        restart.label = "Restart with Cursor".into();
    }
    view.hover = Some(crate::chrome::FeatureTabHit::AgentPick(
        crate::feature::Stage::Build,
        0,
    ));
    view
}

/// `view` with the agent card's model button saying `label`, the pointer on it.
pub(super) fn with_model_button(
    mut view: crate::chrome::FeatureTabView,
    label: &str,
) -> crate::chrome::FeatureTabView {
    for section in &mut view.page.sections {
        if let crate::chrome::PageSection::Agent { stage, model, .. } = section {
            *model = Some(label.into());
            view.hover = Some(crate::chrome::FeatureTabHit::AgentModel(*stage));
        }
    }
    view
}

/// `view` with its agent cards' model and effort buttons, the pointer on
/// the effort's.
pub(super) fn with_effort_button(
    view: crate::chrome::FeatureTabView,
    effort: &str,
) -> crate::chrome::FeatureTabView {
    let mut view = with_model_button(view, "Model: opus");
    for section in &mut view.page.sections {
        if let crate::chrome::PageSection::Agent {
            stage, effort: e, ..
        } = section
        {
            *e = Some(effort.into());
            view.hover = Some(crate::chrome::FeatureTabHit::AgentEffort(*stage));
        }
    }
    view
}

/// Build set to a fresh agent per milestone, the pointer on the other choice.
pub(super) fn feature_tab_milestone_mode() -> crate::chrome::FeatureTabView {
    use crate::chrome::PageSection;
    let mut view = feature_tab();
    let after = (view.page.sections.iter())
        .position(|s| matches!(s, PageSection::Agent { .. }))
        .map_or(0, |i| i + 1);
    view.page.sections.insert(
        after,
        PageSection::AgentChoice {
            of: crate::chrome::ChoiceOf::Milestones,
            fresh: true,
        },
    );
    view.hover = Some(crate::chrome::FeatureTabHit::AgentChoice(
        crate::chrome::ChoiceOf::Milestones,
        0,
    ));
    view
}

/// An agent open on Plan, waiting for its model to be picked and its prompt
/// sent.
pub(super) fn feature_tab_held() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, Dot, PageButton, PageSection, StagePage};
    use crate::{agents::icons::AgentIcon, chrome::ButtonStyle, feature::Stage};
    let mut view = feature_tab();
    select_node(&mut view, 1);
    let picks = ["Claude Code", "Codex", "Cursor"]
        .iter()
        .enumerate()
        .map(|(i, name)| crate::chrome::AgentChip {
            icon: AgentIcon::from_agent(name),
            name: (*name).into(),
            lit: i == 0,
            off: false,
        })
        .collect();
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Plan".into(),
        about: Stage::Plan.about().into(),
        status: Some(tab_line("not written yet", CheckTone::Note)),
        buttons: vec![
            button("Send prompt", ButtonStyle::Primary),
            button("Show agent", ButtonStyle::Plain),
        ],
        sections: vec![PageSection::Agent {
            research: None,
            stage: crate::feature::Stage::Plan,
            icon: AgentIcon::from_agent("Claude Code"),
            name: "Claude Code".into(),
            dot: Dot::Blocked,
            status: "your turn \u{b7} send the prompt".into(),
            tail: Vec::new(),
            buttons: vec![0, 1],
            picks,
            model: None,
            effort: None,
            waits: true,
        }],
    };
    view
}

/// On AI review with the code changed since: the last review to look at,
/// and the earlier ones in the history under it, the oldest shown.
pub(super) fn feature_tab_review_rounds() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, FindingCard, FindingTag, NodeMark, PageButton, PageSection,
        StagePage,
    };
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 5, NodeMark::Later, "");
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    let card = |tag, title: &str, state: &str, place: &str, fix: &str, settled, buttons| {
        PageSection::Finding(FindingCard {
            sheet: None,
            tag,
            title: title.into(),
            state: state.into(),
            item: None,
            place: place.into(),
            body: String::new(),
            preview: Vec::new(),
            fix: fix.into(),
            note: String::new(),
            comment: String::new(),
            comment_buttons: Vec::new(),
            head: 0,
            made: state == "fix made",
            settled,
            collapsed: false,
            folds: false,
            stripe: None,
            field: None,
            field_hint: "",
            clock: String::new(),
            selected: false,
            buttons,
        })
    };
    let round = |name: &str, said: &str, button: usize| PageSection::File {
        name: name.into(),
        state: tab_line(said, CheckTone::Note),
        buttons: vec![button],
    };
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "AI review".into(),
        about: Stage::AiReview.about().into(),
        status: Some(tab_line("Comes after Verify", CheckTone::Note)),
        buttons: vec![
            button("Show in diff", ButtonStyle::Quiet),
            button("Show", ButtonStyle::Plain),
            button("Hide", ButtonStyle::Plain),
        ],
        sections: vec![
            PageSection::Review(crate::chrome::ReviewSummary {
                label: "Findings".into(),
                counts: vec![(FindingTag::High, 1), (FindingTag::Medium, 1)],
                open: vec![0, 0],
                decided: 2,
                refused: 0,
                total: 2,
                words: "1 being fixed \u{b7} 1 fix made".into(),
                notes: vec![tab_line(
                    "From the last review. The code has changed since.",
                    CheckTone::Note,
                )],
                buttons: Vec::new(),
            }),
            card(
                FindingTag::High,
                "Retry stops one short",
                "being fixed",
                "r2-1 \u{b7} login.py:6",
                "Fix: Stop at n.",
                None,
                vec![0],
            ),
            card(
                FindingTag::Medium,
                "Empty name logs in",
                "fix made",
                "r2-2 \u{b7} login.py:9",
                "Fix: Refuse an empty name.",
                None,
                Vec::new(),
            ),
            PageSection::History,
            round("AI review run 2", "2 fixed", 1),
            round(
                "AI review run 1",
                "1 fixed \u{b7} 1 raised again \u{b7} 1 dismissed",
                2,
            ),
            card(
                FindingTag::Medium,
                "Title breaks with no name",
                "raised again",
                "r1-2 \u{b7} login.py:2",
                "Your fix: Fall back to the plain title",
                Some(crate::chrome::Settled::Decided),
                Vec::new(),
            ),
            card(
                FindingTag::Low,
                "Unused import",
                "fixed",
                "r1-1 \u{b7} login.py:1",
                "",
                Some(crate::chrome::Settled::Decided),
                Vec::new(),
            ),
        ],
    };
    view
}

/// At AI review, its findings sent to the Build agent, which runs again.
pub(super) fn feature_tab_fixed_code() -> crate::chrome::FeatureTabView {
    use crate::chrome::NodeMark;
    let mut view = feature_tab();
    at_stage(&mut view, 3, NodeMark::Current, "working 2m");
    for node in &mut view.rail[4..=5] {
        node.mark = NodeMark::Ran;
        node.line = "1h ago".into();
    }
    turned_back(&mut view, 5);
    view
}

/// AI review's findings sent back to the Build agent, running on them.
pub(super) fn feature_tab_fixing() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, NodeMark, PageButton, PageSection, StagePage,
    };
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab();
    at_stage(&mut view, 5, NodeMark::Paused, "making fixes");
    view.rail[3].mark = NodeMark::Fixing;
    view.rail[3].line = "working again".into();
    turned_back(&mut view, 5);
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "AI review".into(),
        about: Stage::AiReview.about().into(),
        status: None,
        buttons: vec![PageButton {
            label: "Show agent".into(),
            style: ButtonStyle::Plain,
        }],
        sections: vec![
            PageSection::Agent {
                research: None,
                stage: crate::feature::Stage::Build,
                icon: AgentIcon::Claude,
                name: "claude".into(),
                dot: Dot::Working,
                status: "Build agent \u{b7} working again".into(),
                tail: Vec::new(),
                buttons: vec![0],
                picks: Vec::new(),
                model: None,
                effort: None,
                waits: false,
            },
            PageSection::AgentChoice {
                of: crate::chrome::ChoiceOf::Fixes,
                fresh: false,
            },
            crate::chrome::PageSection::Lines {
                label: "Findings".into(),
                lines: vec![tab_line("2 being fixed", CheckTone::Note)],
            },
        ],
    };
    view
}

/// AI review at work, Build done: the reviewer's card, then the card of the
/// agent fixes go to, each with its own chips, the fixes' with its model.
pub(in crate::chrome) fn feature_tab_fix_picks() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, NodeMark, PageButton, PageSection, StagePage,
    };
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab();
    at_stage(&mut view, 5, NodeMark::Current, "reviewing");
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "AI review".into(),
        about: Stage::AiReview.about().into(),
        status: None,
        buttons: vec![PageButton {
            label: "Show agent".into(),
            style: ButtonStyle::Plain,
        }],
        sections: vec![
            PageSection::Agent {
                research: None,
                stage: Stage::AiReview,
                icon: AgentIcon::Cursor,
                name: "Cursor".into(),
                dot: Dot::Working,
                status: "working \u{b7} tab 3".into(),
                tail: Vec::new(),
                buttons: vec![0],
                picks: agent_chips(1, true),
                model: None,
                effort: None,
                waits: false,
            },
            PageSection::Agent {
                research: None,
                stage: Stage::Build,
                icon: AgentIcon::Claude,
                name: "Claude Code".into(),
                dot: Dot::Done,
                status: "Build agent \u{b7} next fixes: a fresh Claude Code".into(),
                tail: Vec::new(),
                buttons: Vec::new(),
                picks: agent_chips(0, false),
                model: Some("Model: default".into()),
                effort: None,
                waits: false,
            },
            PageSection::Lines {
                label: "Findings".into(),
                lines: vec![tab_line("none yet", CheckTone::Note)],
            },
        ],
    };
    view
}

/// Ship with nothing ticked, its card picking the agent that writes the
/// summary and resolves conflicts.
pub(super) fn feature_tab_ship_picks() -> crate::chrome::FeatureTabView {
    use crate::chrome::{Dot, PageSection};
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab_ship_finish();
    view.page.sections.insert(
        0,
        PageSection::Agent {
            research: None,
            stage: Stage::Ship,
            icon: AgentIcon::Generic,
            name: String::new(),
            dot: Dot::Unknown,
            status: String::new(),
            tail: Vec::new(),
            buttons: Vec::new(),
            picks: agent_chips(0, false),
            model: Some("Model: default".into()),
            effort: None,
            waits: false,
        },
    );
    view
}

/// The rows unfolded, by group, with what each can become.
pub(super) fn feature_tab_unfolded() -> crate::chrome::FeatureTabView {
    use crate::chrome::{FeatureRepoRow, RepoKind, RepoNote};
    let mut view = feature_tab();
    view.expanded = true;
    let offered = |name: &str, line: &str, group: Option<&str>| FeatureRepoRow {
        name: name.into(),
        line: line.into(),
        kind: RepoKind::Other,
        group: group.map(str::to_owned),
        busy: false,
        buttons: vec!["Feature", "Context"],
        remove: false,
        stat: None,
    };
    view.repos[0].group = Some("In feature".into());
    view.repos[0].buttons = vec!["Context"];
    view.repos[1].buttons = vec!["Open PR", "Context"];
    view.repos[2].group = Some("Context, read only".into());
    view.repos[2].line = "~/Work/aft/shared".into();
    view.repos[2].buttons = vec!["Feature"];
    view.repos.extend([
        offered("auth", "removed 2h ago", Some("Removed")),
        offered("infra", "main", Some("Not added")),
        offered("billing", "develop", None),
    ]);
    view.repo_notes = vec![RepoNote {
        caption: "tools".into(),
        text: "couldn't read: no such folder".into(),
        error: true,
    }];
    view
}

/// The keyboard on the repositories' rows, on shared with its Feature
/// button picked, the pointer on a row's other button.
pub(super) fn feature_tab_repos() -> crate::chrome::FeatureTabView {
    let mut view = feature_tab_unfolded();
    view.focus = crate::chrome::TabArea::Repos;
    view.repo = 2;
    view.picked = Some(0);
    view.hover = Some(crate::chrome::FeatureTabHit::RepoButton(3, 1));
    view.hints[1] = ("Up / Down".into(), "repository".into());
    view.hints[2] = ("Enter".into(), "feature button".into());
    view
}

/// A shipped feature unfolded: its rows, and nothing to do on them.
pub(super) fn feature_tab_shipped() -> crate::chrome::FeatureTabView {
    let mut view = feature_tab_done();
    view.expanded = true;
    view.more = 0;
    for row in &mut view.repos {
        row.buttons.clear();
        row.remove = false;
    }
    view.repos[0].group = Some("In feature".into());
    view.repos[2].group = Some("Context, read only".into());
    view
}

/// A shipped feature's retro agent writing its retro: its card says so, and
/// nothing to start or review shows until it is quiet.
pub(super) fn feature_tab_retro_writing() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, Dot, PageButton, PageSection};
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab_done();
    view.page.buttons.push(PageButton {
        label: "Show agent".into(),
        style: ButtonStyle::Plain,
    });
    view.page.sections.insert(
        0,
        PageSection::Agent {
            research: None,
            stage: Stage::Ship,
            icon: AgentIcon::Claude,
            name: "Retro \u{b7} claude".into(),
            dot: Dot::Working,
            status: "writing the retro \u{b7} started 1m ago".into(),
            tail: Vec::new(),
            buttons: vec![1],
            picks: Vec::new(),
            model: None,
            effort: None,
            waits: false,
        },
    );
    view
}

/// The retro written: its card says it waits on the user, Review retro the
/// page's first button and Retro again beside it.
pub(super) fn feature_tab_retro_written() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, Dot, PageButton, PageSection};
    let mut view = feature_tab_retro_writing();
    for (label, style) in [
        ("Review retro", ButtonStyle::Primary),
        ("Retro again", ButtonStyle::Quiet),
    ] {
        view.page.buttons.push(PageButton {
            label: label.into(),
            style,
        });
    }
    if let Some(PageSection::Agent {
        dot,
        status,
        buttons,
        ..
    }) = view.page.sections.first_mut()
    {
        *dot = Dot::Blocked;
        *status = "retro written \u{b7} review it \u{b7} started 4m ago".into();
        *buttons = vec![1, 2];
    }
    view
}

/// A project's repositories couldn't be listed: said under the rows, not
/// taken for it having none.
pub(super) fn feature_tab_repos_failed() -> crate::chrome::FeatureTabView {
    let mut view = feature_tab();
    view.expanded = true;
    view.repos[0].group = Some("In feature".into());
    view.repos[2].group = Some("Context, read only".into());
    view.repo_notes = vec![
        crate::chrome::RepoNote {
            caption: "tools".into(),
            text: "couldn't read: no such folder".into(),
            error: true,
        },
        crate::chrome::RepoNote {
            caption: "admin".into(),
            text: "looking\u{2026}".into(),
            error: false,
        },
    ];
    view
}

/// The repositories couldn't be read.
pub(super) fn feature_tab_repos_error() -> crate::chrome::FeatureTabView {
    let mut view = feature_tab();
    view.repos_error = Some("git status in api: fatal: not a git repository".into());
    view
}

/// Eleven repositories, more than a narrow tab's strip holds: from the
/// first, the pointer on the "+N" chip standing for those after.
pub(super) fn feature_tab_more_repos() -> crate::chrome::FeatureTabView {
    let mut view = feature_tab();
    let row = view.repos[0].clone();
    view.repos = [
        "api",
        "web-frontend",
        "shared",
        "billing-service",
        "search-index",
        "mobile-app",
        "infra",
        "docs-site",
        "auth",
        "analytics-pipeline",
        "payments-gateway",
    ]
    .map(|name| crate::chrome::FeatureRepoRow {
        name: name.into(),
        ..row.clone()
    })
    .to_vec();
    let l = crate::chrome::feature_tab_layout(
        &view,
        crate::geometry::Rectangle::from_size((850, TAB_HEIGHT).into()),
    );
    view.hover = l
        .more_repos
        .last()
        .map(|(_, i, _)| crate::chrome::FeatureTabHit::MoreRepos(*i));
    view
}

/// The keyboard on a repository past the strip's first chips: it starts
/// at that one, after "N+" for those before.
pub(super) fn feature_tab_more_repos_mid() -> crate::chrome::FeatureTabView {
    let mut view = feature_tab_more_repos();
    view.hover = None;
    view.focus = crate::chrome::TabArea::Repos;
    view.repo = 9;
    view
}

/// So narrow the longer stages' labels take two lines; web being
/// touched (its chip's dot blinks), shared adding lines only.
pub(super) fn feature_tab_rail_wrap() -> crate::chrome::FeatureTabView {
    let mut view = feature_tab();
    view.repos[1].busy = true;
    view.repos[2].stat = Some(Stat {
        files: 2,
        added: 7,
        removed: 0,
    });
    at_stage(
        &mut view,
        6,
        crate::chrome::NodeMark::Current,
        "3 of 9 viewed",
    );
    view
}

/// Manual test's page: a criterion of each kind, one long enough to wrap, a
/// fix made to try again, a failure the next fixes send; `note`: a failure's note being written on its card.
pub(super) fn feature_tab_manual_test(note: bool) -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, FindingCard, FindingTag, NodeMark, PageButton, PageSection,
        StagePage,
    };
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 7, NodeMark::Current, "1 of 4 passed");
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    // Mark passed greyed while criteria are left, last before the primary.
    let mut buttons = vec![
        button("Plan fixes", ButtonStyle::Primary),
        button("Start sandbox\u{2026}", ButtonStyle::Plain),
        button("Mark passed", ButtonStyle::Off),
    ];
    let (pass, fail, plain, quiet) = (
        ButtonStyle::Passed,
        ButtonStyle::Failed,
        ButtonStyle::Plain,
        ButtonStyle::Quiet,
    );
    // Its buttons, how it went, and its title, state, id, note and steps.
    type Card<'a> = (&'a [(&'a str, ButtonStyle)], FindingTag, [&'a str; 5]);
    let cards: [Card; 4] = [
        (
            &[("Pass", pass), ("Fail\u{2026}", plain)],
            FindingTag::Passed,
            [
                "Export holds both invoices",
                "",
                "AC-1",
                "",
                "Given two invoices\nWhen I export both\nThen one CSV holds both",
            ],
        ),
        (
            &[
                ("Still wrong\u{2026}", quiet),
                ("Pass", plain),
                ("Fail\u{2026}", fail),
            ],
            FindingTag::Failed,
            [
                "Export off with no invoices",
                "fix made: try again",
                "AC-2",
                "What went wrong: The button stays on and exports an empty file",
                "Given no invoices\nWhen I export\nThen the button is off",
            ],
        ),
        (
            &[
                ("Edit note\u{2026}", quiet),
                ("Pass", plain),
                ("Fail", fail),
            ],
            FindingTag::Failed,
            [
                "Cancelled invoices left out",
                "to fix",
                "AC-3",
                "What went wrong: It shows with a total of 0",
                "Given a cancelled invoice\nWhen I export\nThen it is left out of the file and \
                 of the total at the bottom of the page, and the count above the table goes \
                 down by one",
            ],
        ),
        (
            &[
                ("Pass", plain),
                ("Fail\u{2026}", if note { fail } else { plain }),
            ],
            FindingTag::NotRun,
            [
                "Export takes a second",
                "",
                "AC-4",
                "",
                "Given 500 invoices\nWhen I export\nThen it is done in a second",
            ],
        ),
    ];
    // The row folding them, at the caption's right, as the page has it.
    let fold = crate::features::fold_actions();
    let PageSection::Toolbar { groups } = crate::features::fold_toolbar(&fold) else {
        unreachable!()
    };
    let at = buttons.len();
    let groups = (groups.into_iter())
        .map(|(word, held)| (word, held.iter().map(|i| at + i).collect()))
        .collect();
    buttons.extend(fold.into_iter().map(|(b, _)| b));
    let mut sections = vec![
        PageSection::Lines {
            label: "Criteria".into(),
            lines: vec![tab_line("uncommitted changes in api", CheckTone::Note)],
        },
        PageSection::Toolbar { groups },
    ];
    for (i, (labels, tag, [title, state, place, said, steps])) in cards.into_iter().enumerate() {
        let at = buttons.len();
        buttons.extend(labels.iter().map(|(l, style)| button(l, *style)));
        let writing = note && i == 3;
        let selected = i == if note { 3 } else { 2 };
        // The one passed folded to its line, as passing left it.
        let open = tag != FindingTag::Passed;
        let steps = steps
            .lines()
            .map(|l| {
                let (word, rest) = l.split_once(' ').unwrap_or(("", l));
                let word = ["Given", "When", "Then"].into_iter().find(|w| *w == word);
                (word.unwrap_or(""), rest.to_owned())
            })
            .collect();
        sections.push(PageSection::Finding(FindingCard {
            sheet: Some(Box::new(crate::chrome::SheetRow {
                open,
                steps,
                shots: Vec::new(),
            })),
            tag,
            title: title.into(),
            state: state.into(),
            item: None,
            place: place.into(),
            body: String::new(),
            preview: Vec::new(),
            fix: String::new(),
            note: said.into(),
            comment: String::new(),
            comment_buttons: Vec::new(),
            head: 0,
            made: i == 1,
            settled: (tag == FindingTag::Passed).then_some(crate::chrome::Settled::Passed),
            collapsed: !open,
            folds: false,
            // Not sent yet: the next fixes send it.
            stripe: (i == 2).then_some(crate::chrome::CardStripe::ToFix),
            field: writing.then(|| Line::from("Takes 4 seconds")),
            field_hint: "",
            clock: String::new(),
            selected,
            buttons: (at..at + labels.len()).collect(),
        }));
    }
    view.page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: Stage::ManualTest.label().into(),
        about: Stage::ManualTest.about().into(),
        status: None,
        buttons,
        sections,
    };
    // Its counts go in the bar over the page.
    view.test_strip = Some(crate::chrome::TestStrip {
        passed: 1,
        failed: 2,
        untested: 1,
        text: "1 passed \u{b7} 2 failed \u{b7} 1 untested \u{b7} 1 fix made \u{b7} 1 to fix".into(),
    });
    if note {
        // Placed before the note's Save and Discard join its card, as the
        // page does; Save is then the page's primary, on its bar.
        crate::features::place_buttons(&mut view.page);
        let at = view.page.buttons.len();
        view.page.buttons.extend([
            button("Discard", ButtonStyle::Quiet),
            button("Save", ButtonStyle::Primary),
        ]);
        if let Some(PageSection::Finding(card)) = view.page.sections.last_mut() {
            card.buttons.extend([at, at + 1]);
        }
        crate::features::fill_only(&mut view.page.buttons, &mut view.page.primary, at + 1);
        view.hints = [
            ("Enter", "save"),
            ("Shift+Enter", "new line"),
            (crate::ui::text_field::DISCARD_KEY, "discard"),
            ("Esc", "keep draft"),
        ]
        .iter()
        .map(|(k, w)| ((*k).to_owned(), (*w).to_owned()))
        .collect();
    }
    view
}

/// Manual test's page with a comment of the user's own after the criteria,
/// open and selected, written on an area of the app's page: Make fixes and
/// Plan fixes over them, Add issue….
pub(super) fn feature_tab_manual_comment() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, FindingCard, FindingTag, PageButton, PageSection};
    let mut view = feature_tab_manual_test(false);
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    let page = &mut view.page;
    page.buttons[0] = button("Make fixes", ButtonStyle::Primary);
    page.buttons
        .insert(1, button("Plan fixes", ButtonStyle::Plain));
    page.buttons
        .insert(3, button("Add issue\u{2026}", ButtonStyle::Plain));
    // What the cards and the toolbar name moved on by the two.
    for section in &mut page.sections {
        let ids = match section {
            // Folded, so the comment shows.
            PageSection::Finding(card) => {
                card.selected = false;
                card.collapsed = true;
                if let Some(sheet) = card.sheet.as_mut() {
                    sheet.open = false;
                }
                &mut card.buttons
            }
            PageSection::Toolbar { groups } => {
                for (_, ids) in groups.iter_mut() {
                    ids.iter_mut().for_each(|b| *b += 2);
                }
                continue;
            }
            _ => continue,
        };
        ids.iter_mut().for_each(|b| *b += 2);
    }
    let at = page.buttons.len();
    page.buttons.extend([
        button("Edit\u{2026}", ButtonStyle::Quiet),
        button("Delete", ButtonStyle::Quiet),
        button("Done", ButtonStyle::Plain),
        button("Not done", ButtonStyle::Failed),
    ]);
    page.sections.push(PageSection::Finding(FindingCard {
        sheet: Some(Box::new(crate::chrome::SheetRow {
            open: true,
            steps: vec![
                ("", "Make the settings page look better".to_owned()),
                ("", "Cards for each group, not one long table".to_owned()),
            ],
            shots: golden_shots(),
        })),
        tag: FindingTag::Failed,
        title: "Make the settings page look better\u{2026}".into(),
        state: "to fix".into(),
        item: None,
        place: "C1".into(),
        // Written on an area selected on the app's page.
        body: "On /settings: SettingsTable and 2 more".into(),
        preview: Vec::new(),
        fix: String::new(),
        note: String::new(),
        comment: String::new(),
        comment_buttons: Vec::new(),
        head: 0,
        made: false,
        settled: None,
        collapsed: false,
        folds: false,
        stripe: Some(crate::chrome::CardStripe::ToFix),
        field: None,
        field_hint: "",
        clock: String::new(),
        selected: true,
        buttons: (at..at + 4).collect(),
    }));
    if let Some(strip) = view.test_strip.as_mut() {
        strip.failed = 3;
        strip.text =
            "1 passed \u{b7} 2 failed \u{b7} 1 untested \u{b7} 1 issue open \u{b7} 1 fix made \u{b7} 2 to fix"
                .into();
    }
    view
}

/// Manual test's page searched for "total": nothing hidden, the places
/// tinted, the first gone to, the field with the keys.
pub(super) fn feature_tab_manual_search() -> crate::chrome::FeatureTabView {
    use crate::chrome::{MatchKey, SearchBar};
    let mut view = feature_tab_manual_test(false);
    view.marks.needle = "total".into();
    // The third criterion's card, by its section.
    let card = (view.page.sections.iter().enumerate())
        .filter(|(_, s)| matches!(s, crate::chrome::PageSection::Finding(_)))
        .nth(2)
        .map(|(k, _)| k);
    view.marks.found_at = Some(MatchKey { card, nth: 0 });
    view.search = Some(SearchBar {
        query: Line::from("total"),
        placeholder: "Search the page".into(),
        count: "1 of 2".into(),
        found: true,
        focused: true,
        whole: false,
    });
    view.hints = [
        ("Enter / Shift+Enter", "next / previous match"),
        ("Esc", "clear"),
    ]
    .iter()
    .map(|(k, w)| ((*k).to_owned(), (*w).to_owned()))
    .collect();
    view
}

/// Manual test's page with text selected across an open criterion's
/// lines, from its title into its steps.
pub(super) fn feature_tab_manual_select() -> crate::chrome::FeatureTabView {
    use crate::chrome::{TextPick, TextSpot};
    let mut view = placed(feature_tab_manual_test(false));
    let frame = crate::geometry::Rectangle::from_size((860, TAB_HEIGHT).into());
    let layout = crate::chrome::feature_tab_layout(&view, frame);
    let first = (layout.texts.iter())
        .position(|t| t.card.is_some_and(|c| c > 0))
        .expect("a criterion's line");
    let (anchor, cursor) = (
        TextSpot { line: first, ch: 4 },
        TextSpot {
            line: first + 3,
            ch: 9,
        },
    );
    let said = |s: TextSpot| layout.line_text(s.line).expect("a line").to_owned();
    view.marks.pick = Some(TextPick {
        anchor,
        cursor,
        said: [said(anchor), said(cursor)],
    });
    view.hints = [
        ("Ctrl+C / y", "copy"),
        ("* / #", "search it"),
        ("Esc", "unselect"),
    ]
    .iter()
    .map(|(k, w)| ((*k).to_owned(), (*w).to_owned()))
    .collect();
    view
}

#[test]
fn the_page_text_under_the_pointer_selects_and_copies_as_it_reads() {
    use crate::chrome::{Piece, TabColumn, TextPick, TextSpot};
    let mut view = feature_tab_manual_test(false);
    let frame = crate::geometry::Rectangle::from_size((860, TAB_HEIGHT).into());
    let layout = crate::chrome::feature_tab_layout(&view, frame);
    // AC-2 is open: its title, its id line, then "Given" beside its step.
    let line = (layout.texts.iter())
        .position(|t| t.card == Some(1))
        .expect("AC-2's title");
    let text = |n: usize| layout.line_text(n).expect("a line").to_owned();
    assert_eq!(text(line), "Export off with no invoices");
    assert_eq!(text(line + 2), "Given");
    let rect = |n: usize| layout.pieces[TabColumn::Page as usize][layout.texts[n].piece].0;
    let start = rect(line);
    let at = |x: i32, y: i32| layout.text_at(&view, (x, y).into(), false);
    let mid = start.loc.y + start.size.h / 2;
    assert_eq!(at(start.loc.x + 1, mid), Some(TextSpot { line, ch: 0 }));
    // Off the page's text: nothing, unless near.
    assert_eq!(at(start.loc.x - 40, mid), None);
    let near = layout.text_at(&view, (start.loc.x - 40, mid).into(), true);
    assert_eq!(near, Some(TextSpot { line, ch: 0 }));
    // From the title into the step beside "Given": lines side by side
    // joined by a space, others by a new line; backwards the same.
    let pick = |anchor: TextSpot, cursor: TextSpot| TextPick {
        anchor,
        cursor,
        said: [text(anchor.line), text(cursor.line)],
    };
    let (from, to) = (
        TextSpot { line, ch: 7 },
        TextSpot {
            line: line + 3,
            ch: 2,
        },
    );
    view.marks.pick = Some(pick(to, from));
    let copied = layout.picked_text(&view).expect("text selected");
    assert_eq!(
        copied,
        format!("off with no invoices\n{}\nGiven no", text(line + 1))
    );
    // Painted: a ground under each line it takes.
    let laid = crate::chrome::feature_tab_layout(&view, frame);
    let grounds = laid.pieces[TabColumn::Page as usize]
        .iter()
        .filter(|(_, p)| matches!(p, Piece::Picked { .. }))
        .count();
    assert_eq!(grounds, 4);
    // Once the page says something else there, it is gone.
    let mut gone = pick(from, to);
    gone.said[0] = "Something else".into();
    view.marks.pick = Some(gone);
    assert_eq!(layout.picked_text(&view), None);
    let laid = crate::chrome::feature_tab_layout(&view, frame);
    let pieces = &laid.pieces[TabColumn::Page as usize];
    assert!(
        !pieces
            .iter()
            .any(|(_, p)| matches!(p, Piece::Picked { .. }))
    );
}

#[test]
fn the_match_gone_to_is_the_one_tinted_more() {
    use crate::chrome::{MatchKey, Piece, TabColumn};
    let mut view = feature_tab_manual_search();
    let frame = crate::geometry::Rectangle::from_size((860, TAB_HEIGHT).into());
    let currents = |view: &crate::chrome::FeatureTabView| -> Vec<bool> {
        let layout = crate::chrome::feature_tab_layout(view, frame);
        (layout.pieces[TabColumn::Page as usize].iter())
            .filter_map(|(_, p)| match p {
                Piece::Found { current, .. } => Some(*current),
                _ => None,
            })
            .collect()
    };
    let layout = crate::chrome::feature_tab_layout(&view, frame);
    let n = layout.matches.len();
    assert!(n >= 2, "{n}");
    let keys = crate::chrome::match_keys(&layout.matches);
    view.marks.found_at = Some(keys[0]);
    assert_eq!(currents(&view).iter().filter(|c| **c).count(), 1);
    assert!(currents(&view)[0]);
    view.marks.found_at = Some(keys[1]);
    assert!(currents(&view)[1] && !currents(&view)[0]);
    view.marks.found_at = Some(MatchKey {
        card: None,
        nth: 99,
    });
    assert!(!currents(&view).contains(&true));
}

#[test]
fn page_search_finds_the_words_of_agent_and_file_cards() {
    let mut view = feature_tab_plan_ready();
    let frame = crate::geometry::Rectangle::from_size((1180, TAB_HEIGHT).into());
    let mut found = |needle: &str| -> Vec<String> {
        view.marks.needle = needle.into();
        let layout = crate::chrome::feature_tab_layout(&view, frame);
        (layout.matches.iter())
            .filter_map(|m| layout.line_text(m.line).map(str::to_owned))
            .collect()
    };
    assert_eq!(found("codex"), ["codex"]);
    assert_eq!(found("tab 2"), ["your turn \u{b7} tab 2"]);
    assert!(found("plan.md").contains(&"plan.md".to_owned()));
    assert!(found("ready for review").contains(&"ready for review".to_owned()));
}

#[test]
fn page_search_finds_a_fix_rounds_fixes() {
    let mut view = feature_tab_verify_fixes();
    view.marks.needle = "streams its rows".into();
    let frame = crate::geometry::Rectangle::from_size((1180, TAB_HEIGHT).into());
    let layout = crate::chrome::feature_tab_layout(&view, frame);
    let lines: Vec<&str> = (layout.matches.iter())
        .filter_map(|m| layout.line_text(m.line))
        .collect();
    assert_eq!(lines, ["Export streams its rows"]);
}

#[test]
fn a_folded_fix_round_counts_its_matches_and_opens_on_one() {
    use crate::chrome::{PageSection, RoundAsked};
    use crate::features::page_search::{open_every_card, open_found_card};
    let mut view = feature_tab_verify_fixes();
    let k = (view.page.sections.iter())
        .position(|s| matches!(s, PageSection::Round(c) if !c.open))
        .expect("a folded round");
    if let PageSection::Round(card) = &mut view.page.sections[k] {
        card.asked = vec![RoundAsked {
            id: String::new(),
            title: "The output file is left half written".into(),
            note: String::new(),
            now: None,
        }];
    }
    view.marks.needle = "half written".into();
    let frame = crate::geometry::Rectangle::from_size((1180, TAB_HEIGHT).into());
    assert!(
        crate::chrome::feature_tab_layout(&view, frame)
            .matches
            .is_empty(),
        "folded"
    );
    let mut open = view.clone();
    open_every_card(&mut open);
    let keys = crate::chrome::match_keys(&crate::chrome::feature_tab_layout(&open, frame).matches);
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].card, Some(k));
    view.marks.found_at = Some(keys[0]);
    open_found_card(&mut view);
    assert!(matches!(&view.page.sections[k], PageSection::Round(c) if c.open));
    assert!(
        crate::chrome::feature_tab_layout(&view, frame)
            .found_at
            .is_some()
    );
}

/// Manual test's page with its sandbox running, its app with three pages:
/// a button for each past the first, all at the title.
pub(super) fn feature_tab_manual_pages() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, PageButton};
    let mut view = feature_tab_manual_test(false);
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    view.page.buttons[2] = button("Open app", ButtonStyle::Plain);
    for (label, style) in [
        ("Django admin", ButtonStyle::Quiet),
        ("Expo web", ButtonStyle::Quiet),
        ("Open to network\u{2026}", ButtonStyle::Quiet),
        ("Restart", ButtonStyle::Quiet),
        ("Reset data\u{2026}", ButtonStyle::Quiet),
        ("Stop\u{2026}", ButtonStyle::Quiet),
        ("Commands\u{2026}", ButtonStyle::Quiet),
    ] {
        view.page.buttons.push(button(label, style));
    }
    view
}

/// Manual test's page of a feature taken over from another machine, its
/// sandbox still running there: Hand back last at the title.
pub(super) fn feature_tab_manual_hand_back() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, PageButton};
    let mut view = feature_tab_manual_test(false);
    view.page.buttons.push(PageButton {
        label: "Hand back".into(),
        style: ButtonStyle::Plain,
    });
    view
}

/// Manual test's page with its fix rounds: one making its fixes, open, on
/// top; in the history under the criteria one over and shown, and one
/// dropped, folded.
pub(super) fn feature_tab_manual_rounds() -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, PageButton, PageSection, RoundAsked, RoundCard,
    };
    let mut view = feature_tab_manual_test(false);
    let first = view.page.buttons.len();
    for (label, style) in [
        ("Open", ButtonStyle::Plain),
        ("Diff", ButtonStyle::Plain),
        ("Hide", ButtonStyle::Plain),
        ("Diff", ButtonStyle::Plain),
        ("Open plan", ButtonStyle::Plain),
        ("Hide", ButtonStyle::Plain),
        ("Open plan", ButtonStyle::Plain),
        ("Show", ButtonStyle::Plain),
    ] {
        view.page.buttons.push(PageButton {
            label: label.into(),
            style,
        });
    }
    let asked = |id: &str, title: &str, note: &str, now: Option<(&str, CheckTone)>| RoundAsked {
        id: id.into(),
        title: title.into(),
        note: note.into(),
        now: now.map(|(text, tone)| tab_line(text, tone)),
    };
    let cards = [
        RoundCard {
            label: fix_label(3),
            dot: Dot::Working,
            state: tab_line(
                "manual test failures \u{b7} making fixes \u{b7} 1 of 2 made",
                CheckTone::Note,
            ),
            meta: "asked by Manual test 20m ago \u{b7} made by the Build agent (Claude Code, \
                   opus) \u{b7} fixes went 12m ago"
                .into(),
            asked: vec![
                asked(
                    "AC-2",
                    "Export off with no invoices",
                    "The button stays on and exports an empty file",
                    Some(("being fixed", CheckTone::Note)),
                ),
                asked(
                    "AC-4",
                    "Totals in the footer",
                    "",
                    Some(("not tried since", CheckTone::Note)),
                ),
            ],
            of: crate::chrome::RoundOf::Fixes,
            fixes: vec![
                (true, "Disable Export with no invoices".into()),
                (false, "Footer sums the shown rows".into()),
            ],
            running: vec![1],
            changed: vec!["2 commits \u{b7} 3 files \u{b7} +48 \u{2212}9".into()],
            groups: Vec::new(),
            open: true,
            nested: false,
            buttons: vec![first, first + 1, first + 2],
        },
        RoundCard {
            label: fix_label(2),
            dot: Dot::Done,
            state: tab_line("2 of 2 made", CheckTone::Ready),
            meta: "asked by Manual test 2h ago \u{b7} made by the Build agent (Cursor) \u{b7} \
                   fixes went 2h ago \u{b7} finished 1h ago \u{b7} took 34 min"
                .into(),
            asked: vec![asked(
                "AC-3",
                "CSV keeps the currency",
                "Amounts lose their symbol (2 screenshots)",
                Some(("passed since", CheckTone::Ready)),
            )],
            of: crate::chrome::RoundOf::Fixes,
            fixes: vec![
                (true, "Write the currency column".into()),
                (true, "Test the CSV header".into()),
            ],
            running: Vec::new(),
            changed: vec!["1 commit \u{b7} 2 files \u{b7} +31 \u{2212}4".into()],
            groups: Vec::new(),
            open: true,
            nested: false,
            buttons: vec![first + 3, first + 4, first + 5],
        },
        RoundCard {
            label: fix_label(1),
            dot: Dot::Unknown,
            state: tab_line("dropped", CheckTone::Note),
            meta: "asked by Manual test 1d ago \u{b7} made by the Build agent (Claude Code)".into(),
            asked: Vec::new(),
            of: crate::chrome::RoundOf::Fixes,
            fixes: Vec::new(),
            running: Vec::new(),
            changed: Vec::new(),
            groups: Vec::new(),
            open: false,
            nested: false,
            buttons: vec![first + 6, first + 7],
        },
    ];
    let mut cards = cards.into_iter().map(PageSection::Round);
    view.page
        .sections
        .insert(0, cards.next().expect("the open round"));
    view.page.sections.push(PageSection::History);
    view.page.sections.extend(cards);
    view
}

/// Manual test's page with its open fix round in fix groups, its agent full
/// before the second: Fresh agent and Keep this agent on its card, and a
/// line per group with what each cost.
pub(super) fn feature_tab_fix_groups() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, CheckTone, Dot, PageButton, PageSection};
    let mut view = feature_tab_manual_rounds();
    let first = view.page.buttons.len();
    for (label, style) in [
        ("Fresh agent", ButtonStyle::Primary),
        ("Keep this agent", ButtonStyle::Plain),
    ] {
        view.page.buttons.push(PageButton {
            label: label.into(),
            style,
        });
    }
    let Some(PageSection::Round(card)) = view.page.sections.first_mut() else {
        unreachable!("the open round is first");
    };
    card.dot = Dot::Blocked;
    card.state = tab_line(
        "manual test failures \u{b7} agent full \u{b7} 1 of 3 made",
        CheckTone::Blocker,
    );
    card.meta
        .push_str(" \u{b7} plan 98k \u{b7} 2 fix groups \u{b7} 47k tokens");
    card.fixes.push((false, "Totals test".into()));
    card.running = Vec::new();
    card.groups = vec![
        "Group 1 \u{b7} export (AC-2) \u{b7} run 5 (fresh) \u{b7} 140k \u{b7} 47k tokens".into(),
        "Group 2 \u{b7} footer (AC-4) \u{b7} waits: its agent is full".into(),
    ];
    card.buttons.splice(0..0, [first, first + 1]);
    view
}

/// AI review's page as `features::stage_page` lays it out at run 6: round 9
/// open on top, scrolled down to the history of runs 5 to 1, each over the
/// rounds it asked for.
pub(super) fn feature_tab_ai_review_history() -> crate::chrome::FeatureTabView {
    let mut view = crate::features::tests::history_view();
    view.scroll[crate::chrome::TabColumn::Page as usize] = 480.0;
    view
}

/// What fix round `n` is called, as its card says it.
pub(super) fn fix_label(n: u32) -> String {
    crate::feature::fix_round::label(n)
}

/// Fix round `n`'s card on a fixture's page, open or folded, with no buttons.
pub(super) fn round_card(
    n: u32,
    dot: crate::chrome::Dot,
    state: (&str, crate::chrome::CheckTone),
    meta: &str,
    fixes: &[(bool, &str)],
    open: bool,
) -> crate::chrome::PageSection {
    crate::chrome::PageSection::Round(crate::chrome::RoundCard {
        label: fix_label(n),
        dot,
        state: tab_line(state.0, state.1),
        meta: meta.into(),
        asked: Vec::new(),
        of: crate::chrome::RoundOf::Fixes,
        fixes: fixes.iter().map(|(d, t)| (*d, (*t).to_owned())).collect(),
        running: Vec::new(),
        changed: Vec::new(),
        groups: Vec::new(),
        open,
        nested: false,
        buttons: Vec::new(),
    })
}

/// `view` as the tab gets it: its buttons where `features::place_buttons`
/// and `in_menu` put them, unless the fixture placed them; with Build's
/// footer kept, Enter saying the primary's label (a card's, if it holds it),
/// as the footer says the button, and Tab going to the page's cards.
pub(super) fn placed(mut view: crate::chrome::FeatureTabView) -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, PageSection};
    if view.page.primary.is_none() {
        // Starting over is a row of `⋯`, as `features::in_menu` has it.
        if view.page.menu.is_empty() {
            view.page.menu = (view.page.buttons.iter().enumerate())
                .filter(|(_, b)| b.label == "Start over\u{2026}")
                .map(|(i, _)| i)
                .collect();
        }
        crate::features::place_buttons(&mut view.page);
    }
    if view.hints == feature_tab().hints {
        // Tab goes to the page's cards first, named as the footer names them.
        let cards = (view.page.sections.iter()).find_map(|s| match s {
            PageSection::ShipGroup(_) => Some("steps"),
            PageSection::Finding(c) if c.sheet.is_some() => Some("criteria"),
            PageSection::Finding(c) if c.tag.dot().is_some() => Some("checks"),
            PageSection::Finding(_) => Some(match view.page.title.as_str() {
                "AI review" => "findings",
                "Plan review" => "suggestions",
                _ => "comments",
            }),
            _ => None,
        });
        if let Some(cards) = cards {
            view.hints[2].1 = cards.to_owned();
        }
        let buttons = &view.page.buttons;
        let primary = (view.page.primary)
            .or_else(|| buttons.iter().position(|b| b.style == ButtonStyle::Primary))
            .and_then(|i| buttons.get(i));
        match primary.map(|b| crate::features::lower_first(&b.label)) {
            Some(said) => view.hints[1].1 = said,
            None => drop(view.hints.remove(1)),
        }
    }
    view
}

/// The feature tab's fixtures, by name.
pub(super) fn feature_tabs() -> [(&'static str, crate::chrome::FeatureTabView); 66] {
    let views = [
        ("tab_build", feature_tab()),
        ("tab_verify_fixes", feature_tab_verify_fixes()),
        ("tab_open_round", feature_tab_open_round()),
        ("tab_plan_ready", feature_tab_plan_ready()),
        ("tab_verify_failed", feature_tab_verify_failed()),
        ("tab_verify_running", feature_tab_verify_running()),
        ("tab_fix_plan", feature_tab_fix_plan()),
        ("tab_ship_blocked", feature_tab_ship_blocked()),
        ("tab_ship_routes", feature_tab_ship_routes()),
        ("tab_ship_finish", feature_tab_ship_finish()),
        ("tab_ship_review_own", feature_tab_ship_review_own()),
        ("tab_ship_live", feature_tab_ship_live()),
        ("tab_ship_cards", feature_tab_ship_cards()),
        ("tab_ship_conflicts", feature_tab_ship_conflicts()),
        ("tab_ship_ci", feature_tab_ship_ci()),
        ("tab_ship_base_ci", feature_tab_ship_base_ci()),
        ("tab_ship_stopped", feature_tab_ship_stopped()),
        ("tab_ship_after", feature_tab_ship_after()),
        ("tab_done", feature_tab_done()),
        ("tab_later", feature_tab_later()),
        ("tab_review_page", feature_tab_review_page()),
        ("tab_repos", feature_tab_repos()),
        ("tab_unfolded", feature_tab_unfolded()),
        ("tab_shipped", feature_tab_shipped()),
        ("tab_retro_writing", feature_tab_retro_writing()),
        ("tab_retro_written", feature_tab_retro_written()),
        ("tab_repos_failed", feature_tab_repos_failed()),
        ("tab_repos_error", feature_tab_repos_error()),
        ("tab_more_repos", feature_tab_more_repos()),
        ("tab_more_repos_mid", feature_tab_more_repos_mid()),
        ("tab_rail_wrap", feature_tab_rail_wrap()),
        ("tab_picks_later", feature_tab_picks_later()),
        ("tab_picks_running", feature_tab_picks_running()),
        (
            "tab_model_later",
            with_model_button(feature_tab_picks_later(), "Model: default"),
        ),
        (
            "tab_model_long",
            with_model_button(
                feature_tab_picks_running(),
                "Model: claude-opus-4-8[context=1m,effort=high,fast=false]",
            ),
        ),
        (
            "tab_effort_later",
            with_effort_button(feature_tab_picks_later(), "Effort: high"),
        ),
        ("tab_milestone_mode", feature_tab_milestone_mode()),
        ("tab_held", feature_tab_held()),
        ("tab_resume", feature_tab_resume()),
        ("tab_fixing", feature_tab_fixing()),
        ("tab_fixed_code", feature_tab_fixed_code()),
        ("tab_approved", feature_tab_approved()),
        ("tab_locked", feature_tab_locked()),
        ("tab_start_over", feature_tab_start_over()),
        ("tab_discover_brief", feature_tab_discover_brief()),
        ("tab_discover_decisions", feature_tab_discover_decisions()),
        ("tab_discover_research", feature_tab_discover_research()),
        ("tab_plan_long", feature_tab_plan_long()),
        ("tab_manual_test", feature_tab_manual_test(false)),
        ("tab_manual_note", feature_tab_manual_test(true)),
        ("tab_manual_pages", feature_tab_manual_pages()),
        ("tab_manual_search", feature_tab_manual_search()),
        ("tab_manual_select", feature_tab_manual_select()),
        ("tab_review_rounds", feature_tab_review_rounds()),
        ("tab_manual_rounds", feature_tab_manual_rounds()),
        ("tab_fix_groups", feature_tab_fix_groups()),
        ("tab_manual_comment", feature_tab_manual_comment()),
        ("tab_manual_hand_back", feature_tab_manual_hand_back()),
        ("tab_ai_review_history", feature_tab_ai_review_history()),
        ("tab_fix_picks", feature_tab_fix_picks()),
        ("tab_ship_picks", feature_tab_ship_picks()),
        ("tab_ship_checking", feature_tab_ship_checking()),
        ("tab_verify_regressed", feature_tab_verify_regressed()),
        ("tab_verify_machine", feature_tab_verify_machine()),
        ("tab_starting", feature_tab_starting(false)),
        ("tab_starting_failed", feature_tab_starting(true)),
    ];
    views.map(|(name, view)| (name, placed(view)))
}

/// A feature being made from an issue: the issue read, then git waiting
/// for another start's command; or, `failed`, its worktrees failed on the
/// second repository, Retry and Discard offered.
pub(super) fn feature_tab_starting(failed: bool) -> crate::chrome::FeatureTabView {
    use crate::features::starting::{Starting, Step, Then};
    use std::time::{Duration, Instant};
    let t = Instant::now();
    let at = |s: u64| t + Duration::from_secs(s);
    let steps = [Step::ReadIssue, Step::Worktrees];
    let mut s = Starting::new("Dark mode for the settings".into(), &steps, Then::Plain, t);
    s.end(Step::ReadIssue, at(2));
    if failed {
        s.repo("api", at(2));
        s.repo("web", at(5));
        s.fail("web already has a branch feature/dark-mode".into());
    } else {
        s.wait(
            "waiting for git (Creating \u{201c}Bulk export\u{201d})".into(),
            at(2),
        );
    }
    s.view(at(14))
}

/// A feature tab `w` wide.
pub(super) fn tab_surface(
    painter: &Painter,
    view: &crate::chrome::FeatureTabView,
    w: i32,
    theme: Theme,
    scale: f64,
) -> (MemoryRenderBuffer, usize) {
    let buffer =
        crate::chrome::feature_tab_composed(painter, view, (w, TAB_HEIGHT).into(), theme, scale);
    (buffer, px(w, scale))
}

/// Cases of `view` as `name_{w}` at each of `widths`.
pub(super) fn tab_cases(
    name: &str,
    view: crate::chrome::FeatureTabView,
    widths: &[i32],
) -> Vec<Case> {
    let view = Arc::new(view);
    (widths.iter())
        .map(|&w| {
            let view = view.clone();
            case(format!("{name}_{w}"), move |painter, theme, scale| {
                tab_surface(painter, &view, w, theme, scale)
            })
        })
        .collect()
}

/// Each feature tab fixture at the widths it shows best at, and Build at
/// all three.
pub(super) fn feature_tab_cases() -> Vec<Case> {
    let widths: [(&str, &[i32]); 66] = [
        ("tab_build", &[860, 1180, 1920]),
        ("tab_plan_ready", &[1180]),
        ("tab_verify_failed", &[1920]),
        ("tab_verify_running", &[1180]),
        ("tab_fix_plan", &[860]),
        ("tab_ship_blocked", &[1180]),
        ("tab_ship_routes", &[1180, 860]),
        ("tab_ship_finish", &[1180]),
        ("tab_ship_review_own", &[1180]),
        ("tab_done", &[1920]),
        ("tab_later", &[860]),
        ("tab_repos", &[1180]),
        ("tab_unfolded", &[860, 1920]),
        ("tab_shipped", &[1180]),
        ("tab_retro_writing", &[1180]),
        ("tab_retro_written", &[1180, 860]),
        ("tab_repos_failed", &[1180]),
        ("tab_repos_error", &[860]),
        ("tab_more_repos", &[850]),
        ("tab_more_repos_mid", &[850]),
        ("tab_rail_wrap", &[500, 1180]),
        ("tab_picks_later", &[1180]),
        ("tab_picks_running", &[860]),
        ("tab_model_later", &[1180]),
        ("tab_model_long", &[860]),
        ("tab_effort_later", &[1180]),
        ("tab_milestone_mode", &[1180, 860]),
        ("tab_held", &[860]),
        ("tab_resume", &[1180, 860]),
        ("tab_fixing", &[1180]),
        ("tab_fixed_code", &[1180, 860]),
        ("tab_approved", &[1180]),
        ("tab_locked", &[1180]),
        ("tab_start_over", &[1180]),
        ("tab_discover_brief", &[1180, 860]),
        ("tab_plan_long", &[1180]),
        ("tab_manual_test", &[1180]),
        ("tab_manual_note", &[860]),
        ("tab_review_rounds", &[1180, 1920, 860]),
        ("tab_verify_fixes", &[1180, 860]),
        ("tab_review_page", &[1180]),
        ("tab_open_round", &[1180, 860]),
        ("tab_manual_pages", &[860]),
        ("tab_manual_search", &[860]),
        ("tab_manual_select", &[860]),
        ("tab_manual_rounds", &[1180, 860, 1920]),
        ("tab_fix_groups", &[1180, 860]),
        ("tab_manual_comment", &[860]),
        ("tab_manual_hand_back", &[1180]),
        ("tab_ship_live", &[1180, 860]),
        ("tab_ship_cards", &[1180]),
        ("tab_ship_conflicts", &[860]),
        ("tab_ship_after", &[1180]),
        ("tab_ai_review_history", &[1920, 860]),
        ("tab_fix_picks", &[1180, 860]),
        ("tab_ship_picks", &[1180, 860]),
        ("tab_ship_ci", &[860]),
        ("tab_ship_base_ci", &[1180]),
        ("tab_ship_stopped", &[860]),
        ("tab_ship_checking", &[1180]),
        ("tab_verify_regressed", &[1180]),
        ("tab_verify_machine", &[860]),
        ("tab_discover_decisions", &[860]),
        ("tab_discover_research", &[1180, 860]),
        ("tab_starting", &[1180, 860]),
        ("tab_starting_failed", &[860]),
    ];
    let views = feature_tabs();
    (widths.into_iter())
        .flat_map(|(name, widths)| {
            let view = &views.iter().find(|(n, _)| *n == name).expect("a fixture").1;
            tab_cases(name, view.clone(), widths)
        })
        .collect()
}

/// The page column drawn in bands holds the pixels it would drawn whole, at
/// fractional scales too, where a band's edge off a whole pixel would show.
#[test]
fn the_page_bands_paint_the_column_as_a_whole() {
    let painter = Painter::new();
    let mut banded = 0;
    for (name, view) in feature_tabs() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for w in [860, 1920] {
                match crate::chrome::bands_match_column(
                    &painter,
                    &view,
                    (w, TAB_HEIGHT).into(),
                    scale,
                ) {
                    Ok(n) => banded += n,
                    Err(why) => panic!("{name} at {w} wide, scale {scale}: {why}"),
                }
            }
        }
    }
    assert!(banded > 0);
}

// ---------------------------------------------------- AI review's findings
