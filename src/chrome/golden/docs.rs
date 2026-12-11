//! The doc tab and the file page.

use super::*;

/// A feature's brief in its tab, as `doc_tab_view` lays it out: the mode
/// switch on the title row, the finishing actions at the foot.
pub(super) fn doc_tab(on: usize, share: f64, wide: bool) -> crate::chrome::ReposView {
    use crate::chrome::{DetailRow, DetailView, Hint, ModeSwitch, ReposButton, ReposView};
    use crate::git::diff::LineKind::Added;
    let hint = |button: ReposButton, key: &str| Hint {
        button,
        label: button.label().into(),
        key: key.into(),
        disabled: None,
        style: Default::default(),
    };
    let text = [
        "# Log in with a password",
        "",
        "People sign in with an email and a password, and stay signed in.",
        "A wrong password says so, without saying which of the two it was. After",
        "five tries the account waits a minute, and says for how long.",
    ];
    // The last line goes on over two rows, the later with no number.
    let rows: Vec<DetailRow> = (text.iter().enumerate())
        .map(|(i, line)| {
            DetailRow::Line(crate::git::diff::Line {
                kind: Added,
                text: (*line).into(),
                raw: None,
                number: if i == 4 { 0 } else { i + 1 },
                old: 0,
                words: Vec::new(),
                syntax: Vec::new(),
            })
        })
        .collect();
    let mut hints = vec![
        hint(ReposButton::SendBack, "Ctrl+Shift+Enter"),
        hint(ReposButton::Approve, "Ctrl+Enter"),
        hint(ReposButton::Comment, "c"),
        hint(ReposButton::Help, "F1"),
        hint(ReposButton::Close, "Esc"),
    ];
    let mut detail = match on {
        // Preview: the page has it all, comments take a line to go on;
        // the title row with its buttons stays over it.
        0 => {
            hints.retain(|h| h.button != ReposButton::Comment);
            DetailView {
                title: "brief.md \u{b7} 4 lines".into(),
                title_buttons: vec![
                    hint(ReposButton::CommentFile, "Shift+C"),
                    hint(ReposButton::SendBack, "Ctrl+Shift+Enter"),
                    hint(ReposButton::Approve, "Ctrl+Enter"),
                ],
                ..Default::default()
            }
        }
        _ => DetailView {
            title: "brief.md \u{b7} 4 lines".into(),
            total: rows.len(),
            gutter: 2,
            plain: true,
            title_buttons: vec![
                hint(ReposButton::CommentFile, "Shift+C"),
                hint(ReposButton::SendBack, "Ctrl+Shift+Enter"),
                hint(ReposButton::Approve, "Ctrl+Enter"),
            ],
            caret: Some((0, 0)),
            focused: true,
            rows,
            ..Default::default()
        },
    };
    crate::chrome::mark_primary(&mut detail.title_buttons);
    let mut labels = vec!["Preview".to_string(), "Review".to_string()];
    if wide {
        labels.push("Split".to_string());
    }
    let title = "Brief \u{b7} Log in with a password".to_string();
    let summary = "ready for review".to_string();
    let density = Default::default();
    ReposView {
        flat: true,
        detail_share: share,
        modes: Some(ModeSwitch { labels, on }),
        ..ReposView::diff_only(title, summary, None, hints, detail, None, density)
    }
}

/// A chat's plan in its review, its agent not waiting on it: only
/// comments, no Approve, no Preview (`DocFile::ChatPlan`).
pub(super) fn doc_chat_plan() -> crate::chrome::ReposView {
    use crate::chrome::ReposButton;
    let mut view = doc_tab(0, 1.0, false);
    let mut review = doc_tab(1, 1.0, false);
    review.hints.retain(|h| h.button != ReposButton::Approve);
    review
        .detail
        .title_buttons
        .retain(|h| h.button != ReposButton::Approve);
    review.detail.title = "your plan \u{b7} 4 lines".into();
    crate::chrome::mark_primary(&mut review.detail.title_buttons);
    view.hints = review.hints;
    view.detail = review.detail;
    view.title = "Plan from the chat".into();
    view.summary =
        "\u{201c}Log in with a password\u{201d} \u{b7} comments go to the agent as a message"
            .into();
    if let Some(modes) = view.modes.as_mut() {
        modes.labels = vec!["Review".into(), "Split".into()];
        modes.on = 0;
    }
    view
}

/// The brief, approved: only read, it reopens until the plan is written
/// (`locked`), and goes on to Plan either way.
pub(super) fn doc_tab_closed(locked: bool) -> crate::chrome::ReposView {
    use crate::chrome::{Hint, ReposButton};
    let mut view = doc_tab(1, 1.0, false);
    let hint = |button: ReposButton, key: &str, label: &str| Hint {
        button,
        label: label.into(),
        key: key.into(),
        disabled: None,
        style: Default::default(),
    };
    let go_on = hint(ReposButton::GoOn, "Ctrl+Enter", "Go to Plan");
    let reopen = hint(ReposButton::Reopen, "Ctrl+Shift+Enter", "Reopen");
    let (mut buttons, mut hints) = (vec![go_on.clone()], vec![go_on]);
    if !locked {
        buttons.insert(0, reopen.clone());
        hints.insert(0, reopen);
    }
    hints.push(hint(ReposButton::Help, "F1", ReposButton::Help.label()));
    hints.push(hint(ReposButton::Close, "Esc", ReposButton::Close.label()));
    view.hints = hints;
    view.detail.title_buttons = buttons;
    crate::chrome::mark_primary(&mut view.detail.title_buttons);
    view.summary = match locked {
        true => "approved \u{b7} locked: Plan has plan.md".into(),
        false => "approved 1h ago by you".into(),
    };
    view.summary_tone = crate::chrome::Tone::Success;
    // A brief's tab has Review and Split only, and this one isn't wide enough
    // for Split.
    view.modes = None;
    view
}

/// A Rust file's diff in its code's colours: a comment opened on the
/// removed side only, a changed line with its words marked, the cursor's
/// row lit with a selection, the caret, a place found and a comment's dot.
pub(super) fn code_diff() -> crate::chrome::ReposView {
    use crate::chrome::{DetailRow, RowMark};
    let mut view = doc_tab(1, 1.0, false);
    let text = [
        "diff --git a/src/git.rs b/src/git.rs",
        "--- a/src/git.rs",
        "+++ b/src/git.rs",
        "@@ -10,7 +10,6 @@ impl Repo {",
        "     /// The branch checked out, if any.",
        "     pub fn branch(&self) -> Option<String> {",
        "-        let head = std::fs::read_to_string(\"HEAD\").ok()?;",
        "-        /* old: read HEAD",
        "-           by hand */",
        "+        let head = std::fs::read_to_string(\".git/HEAD\").ok()?;",
        "+        // Detached: no branch.",
        "         Some(head.trim().to_owned())",
        "     }",
    ];
    let file = crate::git::diff::parse(&(text.join("\n") + "\n")).remove(0);
    let hunk = &file.hunks[0];
    let mut rows = vec![DetailRow::Hunk {
        context: hunk.context.clone(),
        number: 10,
    }];
    rows.extend(hunk.lines.iter().cloned().map(DetailRow::Line));
    let n = rows.len();
    view.detail.title = "src/git.rs \u{b7} +2 \u{2212}3".into();
    view.detail.plain = false;
    view.detail.total = n;
    view.detail.caret = Some((4, 16));
    view.detail.chosen = vec![(4, 8..14)];
    view.detail.found = (0..n)
        .map(|r| match r {
            8 => vec![(18..22, true)],
            _ => Vec::new(),
        })
        .collect();
    view.detail.marks = (0..n)
        .map(|r| RowMark {
            selected: r == 4,
            top: r == 4,
            bottom: r == 4,
            noted: r == 7,
        })
        .collect();
    view.title = "Code review \u{b7} src/git.rs".into();
    view.modes = None;
    view.detail.rows = rows;
    view
}

/// Each doc tab fixture and the width of content it is seen at.
/// A code review with a comment of the user's and an AI review's findings
/// in each of their looks, the cursor on the first finding.
pub(super) fn findings_view() -> crate::chrome::ReposView {
    use crate::chrome::{DetailRow, FindingHead, Hint, ReposButton, RowMark, Tone};
    let mut view = doc_tab(1, 1.0, false);
    let hint = |button: ReposButton, label: &str| Hint {
        button,
        label: label.into(),
        key: String::new(),
        disabled: None,
        style: Default::default(),
    };
    let head = |severity: &str, state: Option<&str>, tone, place: &str| DetailRow::CommentHead {
        who: "AI review",
        finding: Some(FindingHead {
            severity: severity.into(),
            state: state.map(Into::into),
            tone,
        }),
        place: place.into(),
        within: None,
    };
    let line = |text: &str, last, tone| DetailRow::Comment {
        text: text.into(),
        first: false,
        last,
        tone,
        within: None,
    };
    view.detail.title =
        "Bulk export \u{b7} 3 files \u{b7} +3 \u{2212}1 \u{b7} 4 findings, 2 open".into();
    view.detail.title_buttons = vec![
        hint(ReposButton::PrevComment, "Previous comment"),
        hint(ReposButton::NextComment, "Next comment"),
    ];
    view.detail.rows = vec![
        DetailRow::CommentHead {
            who: "Your comment",
            finding: None,
            place: "comment 1 of 1".into(),
            within: None,
        },
        line("Why status here? Check the caller.", true, None),
        head("high", None, Tone::Error, "finding 1 of 4"),
        line("The parser splits on spaces", false, Some(Tone::Error)),
        line("Fix: split on NUL", true, Some(Tone::Error)),
        head("medium", Some("to fix"), Tone::Medium, "finding 2 of 4"),
        line("No timeout on the status read", false, Some(Tone::Medium)),
        DetailRow::CommentHead {
            who: "Your comment",
            finding: None,
            place: String::new(),
            within: Some(Tone::Medium),
        },
        DetailRow::Comment {
            text: "Keep it under a second".into(),
            first: false,
            last: true,
            tone: None,
            within: Some(Tone::Medium),
        },
        head("low", None, Tone::Normal, "finding 3 of 4"),
        line("This name says too little", false, Some(Tone::Normal)),
        DetailRow::Editor {
            text: "It reads fine to me".into(),
            caret: Some(19),
            selection: 0..0,
            first: true,
            last: true,
            within: Some(Tone::Normal),
        },
        head("low", Some("dismissed"), Tone::Muted, "finding 4 of 4"),
        line("Dismissed: it reads fine", true, Some(Tone::Muted)),
    ];
    view.detail.marks = (0..view.detail.rows.len())
        .map(|r| RowMark {
            selected: r == 2,
            top: r == 2,
            bottom: r == 2,
            noted: false,
        })
        .collect();
    view.detail.row_buttons = vec![
        (2, hint(ReposButton::FixFinding, "Fix")),
        (2, hint(ReposButton::DismissFinding, "Dismiss")),
    ];
    view.detail.ticks = vec![(0.0, false), (0.18, true), (0.45, false), (0.82, false)];
    view.detail.part = 0.0;
    view.detail.first = 0;
    view.detail.total = view.detail.rows.len();
    view
}

/// A feature's diff as each stage has it: at AI review with findings left
/// to decide (Plan fixes greyed), all decided (blue, a general comment
/// listed first), and at Code review; then Make fixes, as with nothing of the
/// user's: all decided, and with findings left at the width where the title
/// row is fullest. Those two are about the buttons: their rows are the shared
/// fixture's, comments and all.
pub(super) fn findings_popup(at: u8) -> crate::chrome::ReposView {
    use crate::chrome::{DetailRow, Hint, ReposButton, RowMark, Tone};
    let mut view = findings_view();
    let button = |button: ReposButton, disabled: Option<&str>| Hint {
        button,
        label: button.label().into(),
        key: String::new(),
        disabled: disabled.map(Into::into),
        style: Default::default(),
    };
    let keyed = |b: ReposButton, key: &str, disabled: Option<&str>| Hint {
        key: key.into(),
        label: b.label().to_lowercase(),
        ..button(b, disabled)
    };
    let waits = Some("Decide the 2 findings left first");
    let nav = [
        button(ReposButton::PrevComment, None),
        button(ReposButton::NextComment, None),
    ];
    let (title, summary, buttons, hints): (_, _, Vec<Hint>, Vec<Hint>) = match at {
        0 => (
            "AI review of \u{201c}Bulk export\u{201d}",
            "1 to fix \u{b7} 1 dismissed \u{b7} 2 to decide \u{b7} 1 of 3 files viewed",
            vec![
                button(ReposButton::AddComment, None),
                button(ReposButton::FixAllFindings, None),
                button(ReposButton::MakeFixes, waits),
                button(ReposButton::PlanFixes, waits),
            ],
            vec![
                keyed(ReposButton::AddComment, "Shift+C", None),
                keyed(ReposButton::FixAllFindings, "Shift+F", None),
                keyed(ReposButton::MakeFixes, "Ctrl+Enter", waits),
                keyed(ReposButton::PlanFixes, "Ctrl+Shift+Enter", waits),
            ],
        ),
        1 => (
            "AI review of \u{201c}Bulk export\u{201d}",
            "3 to fix \u{b7} 1 dismissed \u{b7} 0 to decide \u{b7} 1 of 3 files viewed",
            vec![
                button(ReposButton::AddComment, None),
                button(ReposButton::MakeFixes, None),
                button(ReposButton::PlanFixes, None),
            ],
            vec![
                keyed(ReposButton::AddComment, "Shift+C", None),
                keyed(ReposButton::MakeFixes, "Ctrl+Enter", None),
                keyed(ReposButton::PlanFixes, "Ctrl+Shift+Enter", None),
            ],
        ),
        3 => (
            "AI review of \u{201c}Bulk export\u{201d}",
            "3 to fix \u{b7} 1 dismissed \u{b7} 0 to decide \u{b7} 1 of 3 files viewed",
            vec![
                button(ReposButton::AddComment, None),
                button(ReposButton::MakeFixes, None),
                button(ReposButton::PlanFixes, None),
            ],
            vec![
                keyed(ReposButton::AddComment, "Shift+C", None),
                keyed(ReposButton::MakeFixes, "Ctrl+Enter", None),
                keyed(ReposButton::PlanFixes, "Ctrl+Shift+Enter", None),
            ],
        ),
        4 => (
            "AI review of \u{201c}Bulk export\u{201d}",
            "1 to fix \u{b7} 1 dismissed \u{b7} 2 to decide \u{b7} 1 of 3 files viewed",
            vec![
                button(ReposButton::AddComment, None),
                button(ReposButton::FixAllFindings, None),
                button(ReposButton::MakeFixes, waits),
                button(ReposButton::PlanFixes, waits),
            ],
            vec![
                keyed(ReposButton::AddComment, "Shift+C", None),
                keyed(ReposButton::FixAllFindings, "Shift+F", None),
                keyed(ReposButton::MakeFixes, "Ctrl+Enter", waits),
                keyed(ReposButton::PlanFixes, "Ctrl+Shift+Enter", waits),
            ],
        ),
        _ => (
            "Code review of \u{201c}Bulk export\u{201d}",
            "ready for review \u{b7} 3 of 3 files viewed",
            vec![
                button(ReposButton::AddComment, None),
                button(ReposButton::MakeFixes, Some("Add a comment first")),
                button(ReposButton::PlanFixes, Some("Add a comment first")),
                button(ReposButton::Approve, None),
            ],
            vec![
                keyed(ReposButton::AddComment, "Shift+C", None),
                keyed(
                    ReposButton::MakeFixes,
                    "Ctrl+Alt+Enter",
                    Some("Add a comment first"),
                ),
                keyed(
                    ReposButton::PlanFixes,
                    "Ctrl+Shift+Enter",
                    Some("Add a comment first"),
                ),
                keyed(ReposButton::Approve, "Ctrl+Enter", None),
            ],
        ),
    };
    view.title = title.to_string();
    view.summary = summary.to_string();
    view.summary_tone = Tone::Normal;
    view.modes = None;
    view.detail.title = match at {
        0 => "Since its base \u{b7} 3 files \u{b7} +3 \u{2212}1 \u{b7} 4 findings, 2 open",
        _ => "Since its base \u{b7} 3 files \u{b7} +3 \u{2212}1 \u{b7} 4 findings",
    }
    .into();
    view.detail.title_buttons = nav.into_iter().chain(buttons).collect();
    crate::chrome::mark_primary(&mut view.detail.title_buttons);
    view.hints = hints;
    view.hints.push(keyed(ReposButton::Help, "F1", None));
    view.hints.push(keyed(ReposButton::Close, "Esc", None));
    if at == 1 {
        let mut rows = vec![
            DetailRow::Hunk {
                context: "General comments".into(),
                number: 0,
            },
            DetailRow::CommentHead {
                who: "Your comment",
                finding: None,
                place: "comment 1 of 1".into(),
                within: None,
            },
            DetailRow::Comment {
                text: "Log the export's size as well".into(),
                first: false,
                last: true,
                tone: None,
                within: None,
            },
        ];
        rows.extend(view.detail.rows.iter().skip(2).cloned());
        view.detail.marks = vec![RowMark::default(); rows.len()];
        view.detail.total = rows.len();
        view.detail.rows = rows;
        view.detail.row_buttons = Vec::new();
    }
    view
}

pub(super) fn doc_tabs() -> [(&'static str, crate::chrome::ReposView, i32); 16] {
    [
        ("doc_preview_1180", doc_tab(0, 0.0, false), 1180),
        ("doc_review_1180", doc_tab(1, 1.0, false), 1180),
        ("doc_preview_1920", doc_tab(0, 0.0, true), 1920),
        ("doc_split_1920", doc_tab(2, 0.45, true), 1920),
        ("doc_review_850", doc_tab(1, 1.0, false), 850),
        ("doc_approved_1180", doc_tab_closed(false), 1180),
        ("doc_locked_1180", doc_tab_closed(true), 1180),
        ("findings_1180", findings_view(), 1180),
        ("popup_deciding_1180", findings_popup(0), 1180),
        ("popup_decided_1180", findings_popup(1), 1180),
        ("popup_code_review_850", findings_popup(2), 850),
        ("popup_no_comments_1180", findings_popup(3), 1180),
        ("popup_no_comments_850", findings_popup(4), 850),
        ("popup_listed_1180", listed_review(false), 1180),
        ("inline_listed_1180", listed_review(true), 1180),
        ("code_diff_1180", code_diff(), 1180),
    ]
}

/// A feature's code review with its file list, by folder: as a popup, or
/// laid into the feature tab's page (`flat`). Files viewed, not viewed and
/// changed since, a folder partly viewed.
pub(super) fn listed_review(flat: bool) -> crate::chrome::ReposView {
    use crate::chrome::{Check, DirLine, FileLine, LineState, RepoLine, TreeLine};
    let file = |path: &str, check, depth, added, removed, comments| {
        TreeLine::File(FileLine {
            viewed: check == Check::On,
            check,
            code: 'M',
            path: path.into(),
            conflicted: false,
            depth,
            added,
            removed,
            edited: false,
            comments,
        })
    };
    let dir = |name: &str, check, depth| {
        TreeLine::Dir(DirLine {
            check,
            open: true,
            name: name.into(),
            depth,
        })
    };
    let lines = vec![
        TreeLine::Repo(RepoLine {
            check: Check::Partial,
            expanded: Some(true),
            label: "api".into(),
            branch: Some("feature/login".into()),
            dirty: false,
            ahead: 0,
            behind: 0,
            no_upstream: false,
            stashes: 0,
            files: 4,
            added: 62,
            removed: 18,
            chip: None,
            state: LineState::Settled,
            depth: 0,
            repos: 0,
        }),
        dir("src/auth", Check::Partial, 0),
        file("login.rs", Check::On, 1, 40, 12, 2),
        file("session.rs", Check::Partial, 1, 9, 2, 0),
        dir("tests", Check::On, 0),
        file("login.rs", Check::On, 1, 12, 0, 0),
        file("Cargo.toml", Check::Off, 0, 1, 4, 0),
    ];
    let total = lines.len();
    crate::chrome::ReposView {
        diff_tree: true,
        tree_nav: Some(true),
        tree_note: Some(("12 of 31 files left".into(), crate::chrome::Tone::Warning)),
        flat,
        no_header: flat,
        tree_share: crate::chrome::REVIEW_TREE_SHARE,
        grouping: crate::git::repos::Grouping::Folders,
        lines,
        total,
        selected: Some(3),
        ..findings_popup(2)
    }
}

/// A doc tab's buffer, laid over the whole of a `w` wide content area.
pub(super) fn doc_tab_buffer(
    painter: &Painter,
    view: &crate::chrome::ReposView,
    w: i32,
    theme: Theme,
    scale: f64,
) -> MemoryRenderBuffer {
    let area = crate::geometry::Rectangle::from_size((w, TAB_HEIGHT).into());
    painter.repos(view, area, scale, theme.page_palette())
}

/// A file's page in its tab (`DocPageView`): across a 1180 wide tab with
/// the caret's bar and a comment's dot, and beside its review in Split,
/// scrolled.
pub(super) fn doc_pages() -> [(&'static str, crate::chrome::DocPageView); 5] {
    let md = "# Log in with a password\n\nPeople sign in with an **email** and a password, and stay \
              signed in. See [the plan](plan.md#L3).\n\n- [x] A wrong password says so\n- [ ] Five \
              tries wait a minute\n\n```rust\nfn wait() -> Duration {\n    MINUTE\n}\n```\n\n> [!NOTE]\n> \
              Kept for a day.\n\n| Tries | Wait |\n|---|---|\n| 5 | 1 min |\n";
    let blocks = Arc::new(crate::text::markdown::blocks(md));
    let page = |w: i32, top: f64| crate::chrome::DocPageView {
        rect: crate::geometry::Rectangle::from_size((w, 560).into()),
        blocks: blocks.clone(),
        was: None,
        top,
        caret: Some(1),
        caret_row: None,
        said: vec![1, 3],
        cards: Vec::new(),
        chips: ["Comment", "Copy"]
            .map(|label| crate::chrome::Hint {
                button: match label {
                    "Comment" => crate::chrome::ReposButton::Comment,
                    _ => crate::chrome::ReposButton::CopyLines,
                },
                label: label.into(),
                key: String::new(),
                disabled: None,
                style: Default::default(),
            })
            .to_vec(),
        row_h: 20,
        focused: false,
        find: None,
    };
    use crate::chrome::{DetailRow, PageCard, RowMark};
    let plain = RowMark::default();
    let head = |place: &str| DetailRow::CommentHead {
        who: "Your comment",
        finding: None,
        place: place.into(),
        within: None,
    };
    let said = |text: &str, last: bool| DetailRow::Comment {
        text: text.into(),
        first: false,
        last,
        tone: None,
        within: None,
    };
    let cards = vec![
        PageCard {
            block: None,
            rows: vec![
                (head("comment 1 of 3"), plain),
                (said("Say who can reset a password.", true), plain),
            ],
            buttons: Vec::new(),
        },
        PageCard {
            block: Some(1),
            rows: vec![
                (
                    head("comment 2 of 3"),
                    RowMark {
                        selected: true,
                        ..plain
                    },
                ),
                (said("Stay signed in for how long?", false), plain),
                (said("A day, or until the browser closes?", true), plain),
            ],
            buttons: Vec::new(),
        },
        PageCard {
            block: Some(3),
            rows: vec![
                (
                    DetailRow::Editor {
                        text: "Why a minute".into(),
                        caret: Some(12),
                        selection: 0..0,
                        first: true,
                        last: true,
                        within: None,
                    },
                    plain,
                ),
                (
                    DetailRow::Note("Enter saves · Esc keeps a draft".into()),
                    plain,
                ),
            ],
            buttons: [
                crate::chrome::ReposButton::SaveComment,
                crate::chrome::ReposButton::DiscardComment,
            ]
            .map(|button| {
                (
                    1,
                    crate::chrome::Hint {
                        button,
                        label: button.label().into(),
                        key: String::new(),
                        disabled: None,
                        style: Default::default(),
                    },
                )
            })
            .to_vec(),
        },
    ];
    let with_cards = crate::chrome::DocPageView {
        caret: None,
        caret_row: None,
        said: Vec::new(),
        cards,
        chips: Vec::new(),
        row_h: crate::chrome::repos_detail_line(crate::chrome::Density::Comfortable),
        ..page(1180, 0.0)
    };
    [
        ("doc_page_1180", page(1180, 0.0)),
        ("doc_page_split", page(560, 60.0)),
        (
            "doc_page_split_focused",
            crate::chrome::DocPageView {
                focused: true,
                ..page(560, 60.0)
            },
        ),
        (
            "doc_page_found",
            crate::chrome::DocPageView {
                find: Some((
                    "pass".into(),
                    false,
                    Some(crate::chrome::MatchKey { card: None, nth: 1 }),
                )),
                ..with_cards.clone()
            },
        ),
        ("doc_page_cards", with_cards),
    ]
}

// ------------------------------------------------------------ AI work stats

/// Every doc tab fixture.
pub(super) fn doc_tab_cases() -> Vec<Case> {
    (0..doc_tabs().len())
        .map(|i| {
            case(doc_tabs()[i].0, move |painter, theme, scale| {
                let (_, view, w) = &doc_tabs()[i];
                let buffer = doc_tab_buffer(painter, view, *w, theme, scale);
                (buffer, shadowed(*w, scale))
            })
        })
        .collect()
}

/// Every doc page fixture.
pub(super) fn doc_page_cases() -> Vec<Case> {
    (0..doc_pages().len())
        .map(|i| {
            case(doc_pages()[i].0, move |painter, theme, scale| {
                let (_, view) = &doc_pages()[i];
                let buffer = painter.doc_page(view, scale, theme.page_palette());
                (buffer, px(view.rect.size.w, scale))
            })
        })
        .collect()
}
