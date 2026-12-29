//! The review pages' cards and dialogs: AI review's findings, Plan review's
//! suggestions, Code review's views, Verify's checks, the criteria strip,
//! the screenshot viewer and the Ship sheet.

use super::*;

/// AI review's findings in the tab, and the dialogs adding one.
pub(super) fn findings_cases() -> Vec<Case> {
    let mut cases = tab_cases("tab_findings", placed(tab_findings()), &[1180, 860]);
    let dialogs: [Named<crate::chrome::FindingDialogView>; 4] = [
        ("finding_dialog", || finding_dialog(false)),
        ("finding_dialog_error", || finding_dialog(true)),
        ("comment_dialog_shot", comment_dialog_shot),
        ("comment_dialog_pick", comment_dialog_pick),
    ];
    for (name, view) in dialogs {
        cases.push(case(name, move |painter, theme, scale| {
            finding_dialog_surface(painter, &view(), theme, scale)
        }));
    }
    cases
}

/// A finding dialog showing `view`.
pub(super) fn finding_dialog_surface(
    painter: &Painter,
    view: &crate::chrome::FindingDialogView,
    theme: Theme,
    scale: f64,
) -> (MemoryRenderBuffer, usize) {
    let size = IDENTITY_OUTPUT.into();
    let panel = crate::chrome::finding_dialog_layout(view, size).panel;
    let buffer = painter.finding_dialog(view, size, scale, theme.palette());
    (buffer, shadowed(panel.size.w, scale))
}

/// A review page's summary, then `cards`, as
/// `features::review_page` lays them out; `want_all` its button.
pub(super) fn review_sections(
    page: &mut crate::chrome::StagePage,
    label: &str,
    (decided, total): (usize, usize),
    words: &str,
    notes: Vec<crate::chrome::CheckLine>,
    want_all: Option<&str>,
    cards: Vec<crate::chrome::FindingCard>,
) {
    use crate::chrome::{ButtonStyle, PageButton, PageSection, ReviewSummary};
    let mut counts: Vec<(crate::chrome::FindingTag, usize)> = Vec::new();
    for card in &cards {
        match counts.last_mut() {
            Some((tag, n)) if *tag == card.tag => *n += 1,
            _ => counts.push((card.tag, 1)),
        }
    }
    // The page's own button, held by the summary: one already there moves.
    let buttons = want_all
        .map(
            |label| match page.buttons.iter().position(|b| b.label == label) {
                Some(i) => i,
                None => {
                    page.buttons.push(PageButton {
                        label: label.into(),
                        style: ButtonStyle::Plain,
                    });
                    page.buttons.len() - 1
                }
            },
        )
        .into_iter()
        .collect();
    page.sections.push(PageSection::Review(ReviewSummary {
        label: label.into(),
        counts,
        open: Vec::new(),
        decided,
        refused: 0,
        total,
        words: words.into(),
        notes,
        buttons,
    }));
    for mut card in cards {
        // As `features::review_page` has them: each folds, with no heading.
        card.folds = true;
        page.sections.push(PageSection::Finding(card));
    }
}

/// The feature tab on AI review with a card of each kind, in the page's order:
/// the user's own, a finding to decide, one dismissed and closed, and one to
/// fix with the keyboard.
pub(super) fn tab_findings() -> crate::chrome::FeatureTabView {
    use crate::feature::review_import::{Finding, FindingState, Severity};
    use crate::features::stages::review_cards::{CardPage, Item, item_buttons, item_card};
    let mut view = feature_tab();
    view.focus = crate::chrome::TabArea::Findings;
    view.page.title = "AI review".into();
    view.page.about = "Another model reviews the diff".into();
    view.page.buttons.clear();
    view.page.sections.clear();
    let finding = |id: &str, severity, state, title: &str, line| Finding {
        id: id.into(),
        severity,
        file: "login.py".into(),
        line: Some(line),
        title: title.into(),
        state,
        run: 1,
        placed: true,
        ..Finding::default()
    };
    // The user's own, one to decide, one dismissed with a comment, and one
    // to fix with the user's fix and comment.
    let findings = [
        Finding {
            yours: true,
            file: String::new(),
            line: None,
            body: "It reads badly.".into(),
            ..finding("u1", Severity::Medium, FindingState::Fix, "Rename retry", 0)
        },
        Finding {
            body: "The loop runs range(n - 1), so the last try never happens, and a caller \
                   asking for one retry gets none at all."
                .into(),
            fix: "Stop at n.".into(),
            ..finding(
                "r1-1",
                Severity::High,
                FindingState::Open,
                "Retry stops one short",
                6,
            )
        },
        Finding {
            reason: "gone in the next branch".into(),
            note: "The branch after this one drops the old form.".into(),
            ..finding(
                "r1-3",
                Severity::High,
                FindingState::Dismissed,
                "Unused import left behind by the last refactor of the login page",
                1,
            )
        },
        Finding {
            body: "A user with no name raises AttributeError.".into(),
            my_fix: Some("Fall back to the plain title".into()),
            note: "Mind the tests, and the greeting when the name is only spaces: it should \
                   fall back too."
                .into(),
            ..finding(
                "r1-2",
                Severity::Medium,
                FindingState::Fix,
                "Title breaks with no name",
                2,
            )
        },
    ];
    // Each card as the page makes it, its buttons among the page's.
    let mut made = Vec::new();
    for (i, f) in findings.iter().enumerate() {
        let item = Item::Finding(f);
        let on = CardPage {
            decides: true,
            posts: false,
        };
        let actions = item_buttons(item, on);
        let mut card = item_card(item, false, &actions, false);
        let at = view.page.buttons.len();
        (card.buttons.iter_mut().chain(&mut card.comment_buttons)).for_each(|b| *b += at);
        view.page
            .buttons
            .extend(actions.into_iter().map(|(b, _)| b));
        // The last with the keyboard, opened.
        card.selected = i == 3;
        card.collapsed &= !card.selected;
        made.push(card);
    }
    review_sections(
        &mut view.page,
        "Findings",
        (3, 4),
        "1 to decide \u{b7} 2 to fix \u{b7} 1 dismissed",
        Vec::new(),
        Some("Fix all open"),
        made,
    );
    view
}

/// The feature tab on Verify with a card of each way a check can stand, the
/// second with the keyboard.
pub(super) fn tab_checks() -> crate::chrome::FeatureTabView {
    use crate::chrome::{ButtonStyle, FindingCard, FindingTag, NodeMark, PageButton, PageSection};
    use crate::feature::Stage;
    let mut view = feature_tab();
    at_stage(&mut view, 4, NodeMark::Current, "running");
    view.focus = crate::chrome::TabArea::Findings;
    view.page.title = "Verify".into();
    view.page.about = Stage::Verify.about().into();
    view.page.status = None;
    view.page.buttons.clear();
    view.page.sections = vec![PageSection::Lines {
        label: "Checks \u{b7} 1 passed \u{b7} 1 failed \u{b7} 1 running \u{b7} 1 stopped \u{b7} 1 not run \u{b7} 1 skipped"
            .into(),
        lines: Vec::new(),
    }];
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    view.page
        .buttons
        .push(button("Run checks", ButtonStyle::Primary));
    view.page
        .buttons
        .push(button("Stop all", ButtonStyle::Quiet));
    type Card<'a> = (
        &'a [&'a str],
        FindingTag,
        &'a str,
        &'a str,
        &'a str,
        &'a [&'a str],
    );
    let cards: [Card; 6] = [
        (
            &["Show", "Run again", "Skip"],
            FindingTag::Passed,
            "cargo test",
            "1m 12s \u{b7} on older code",
            "api \u{b7} 142 passed",
            &[
                "test tree::walks ... ok",
                "test tree::folds ... ok",
                "test result: ok. 142 passed; 0 failed; 0 ignored",
            ],
        ),
        (
            &["Show", "Run again"],
            FindingTag::Failed,
            "npm test",
            "8s",
            "web \u{b7} exited with 1",
            &[
                "FAIL src/Dialog.test.tsx",
                "  \u{25cf} Dialog \u{203a} closes on Esc",
                "    expect(received).toBe(expected) // a very long line of output that has to stop at the edge of its card, whatever the width of the page is",
                "    Expected: false",
            ],
        ),
        (
            &["Show", "Stop"],
            FindingTag::Running,
            "npm run lint",
            "12s \u{b7} took 1m 40s last run",
            "web",
            &["checking src/App.tsx", "", "", ""],
        ),
        (
            &["Show", "Run again"],
            FindingTag::Stopped,
            "./e2e.sh",
            "4s",
            "feature folder \u{b7} stopped",
            &["starting browsers"],
        ),
        (
            &["Skip"],
            FindingTag::NotRun,
            "cargo clippy",
            "",
            "api",
            &[],
        ),
        (
            &["Don't skip"],
            FindingTag::Skipped,
            "cargo bench",
            "",
            "api \u{b7} skipped for this feature",
            &[],
        ),
    ];
    for (i, (labels, tag, title, state, place, preview)) in cards.into_iter().enumerate() {
        let at = view.page.buttons.len();
        for label in labels {
            view.page.buttons.push(button(label, ButtonStyle::Plain));
        }
        view.page.sections.push(PageSection::Finding(FindingCard {
            sheet: None,
            tag,
            title: title.into(),
            state: state.into(),
            item: None,
            place: place.into(),
            body: String::new(),
            preview: preview.iter().map(|line| (*line).to_owned()).collect(),
            fix: String::new(),
            note: String::new(),
            comment: String::new(),
            comment_buttons: Vec::new(),
            head: 0,
            made: false,
            settled: (tag == FindingTag::Skipped).then_some(crate::chrome::Settled::Skipped),
            collapsed: false,
            folds: false,
            stripe: None,
            field: None,
            field_hint: "",
            clock: String::new(),
            selected: i == 1,
            buttons: (at..at + labels.len()).collect(),
        }));
    }
    view
}

/// The finding dialog, editing a finding's fix.
pub(super) fn finding_dialog(error: bool) -> crate::chrome::FindingDialogView {
    let field = |label, text: &str, placeholder, rows| {
        let at = text.len();
        crate::chrome::FindingFieldView {
            label,
            line: crate::ui::text_field::Line {
                text: text.to_owned(),
                caret: at,
                anchor: at,
                scroll: 0,
            },
            placeholder,
            rows,
        }
    };
    crate::chrome::FindingDialogView {
        title: format!(
            "{} r1-2",
            crate::feature::review_items::words(crate::feature::review_items::ItemOf::Finding)
                .edit_title
        ),
        about: "Title breaks with no name".into(),
        fields: vec![field(
            "Fix",
            "Fall back to the plain title when the user has no name, and add a test for it so \
                 this can't come back later.\nKeep the greeting otherwise.",
            "What should change",
            6,
        )],
        focus: 0,
        action: "Save and fix",
        cancel: "Cancel",
        error: error.then(|| "Say what to fix.".to_owned()),
        hover: None,
        keys: vec![
            ("Tab", "next"),
            ("Shift+Enter", "new line"),
            ("Esc", "close"),
        ],
        shot: None,
    }
}

/// The dialog adding a comment from the criteria strip, its screenshot
/// checkbox ticked.
pub(super) fn comment_dialog_shot() -> crate::chrome::FindingDialogView {
    let mut view = finding_dialog(false);
    view.title = crate::feature::review_items::words(crate::feature::review_items::ItemOf::Finding)
        .add_title
        .to_owned();
    view.about =
        "It goes to the Build agent with the failures, and stays open until you mark it done"
            .into();
    view.fields[0].label = "Comment";
    view.action = "Save";
    view.cancel = "Discard";
    view.shot = Some(true);
    view.keys = vec![("Shift+Enter", "new line"), ("Esc", "close")];
    view
}

/// The dialog adding a comment on an area selected on the app's page: the
/// line saying where under what it is for, no screenshot checkbox, and a
/// draft to keep though nothing is typed.
pub(super) fn comment_dialog_pick() -> crate::chrome::FindingDialogView {
    let mut view = comment_dialog_shot();
    view.about = format!(
        "{}\nOn /orders: OrderTable and 2 more \u{b7} screenshot of the area",
        view.about
    );
    view.fields[0].line = Line::default();
    view.shot = None;
    view.keys = vec![
        ("Shift+Enter", "new line"),
        (crate::ui::text_field::DISCARD_KEY, "discard"),
        ("Esc", "keep draft"),
    ];
    view
}

// ------------------------------------------------ Plan review's suggestions

/// The feature tab on Plan review with the reviewer done and a card of each
/// kind, in the page's order: the user's own (accepted), one to decide
/// citing code (one citation not found), one accepted in the user's words
/// with a comment, one rejected and closed, and a question being answered
/// with the keyboard on its field. `writing`: all decided, the final plan
/// being written from them, so the cards are only to read.
pub(super) fn tab_plan_review(writing: bool) -> crate::chrome::FeatureTabView {
    use crate::chrome::{
        ButtonStyle, CheckTone, Dot, NodeMark, PageButton, PageSection, StagePage,
    };
    use crate::{agents::icons::AgentIcon, feature::Stage};
    let mut view = feature_tab();
    let line = match writing {
        true => "writing the final plan",
        false => "2 to decide",
    };
    at_stage(&mut view, 2, NodeMark::Current, line);
    view.focus = crate::chrome::TabArea::Findings;
    let button = |label: &str, style| PageButton {
        label: label.into(),
        style,
    };
    let mut page = StagePage {
        primary: None,
        menu: Vec::new(),
        title: "Plan review".into(),
        about: Stage::PlanReview.about().into(),
        status: None,
        buttons: Vec::new(),
        sections: Vec::new(),
    };
    let (agent, status, dot) = match writing {
        true => (
            "claude",
            "writing the final plan \u{b7} tab 3",
            Dot::Working,
        ),
        false => ("codex", "done \u{b7} tab 3", Dot::Idle),
    };
    let page_buttons: &[(&str, ButtonStyle)] = match writing {
        true => &[
            ("Show agent", ButtonStyle::Plain),
            ("Change decisions\u{2026}", ButtonStyle::Plain),
            ("Skip review", ButtonStyle::Plain),
            ("Start over\u{2026}", ButtonStyle::Quiet),
        ],
        false => &[
            ("Review in plan", ButtonStyle::Primary),
            ("Show agent", ButtonStyle::Plain),
            ("Ask reviewer", ButtonStyle::Plain),
            ("Accept all open", ButtonStyle::Plain),
            ("Add suggestion\u{2026}", ButtonStyle::Plain),
            ("Skip review", ButtonStyle::Plain),
            ("Start over\u{2026}", ButtonStyle::Quiet),
        ],
    };
    for (label, style) in page_buttons {
        page.buttons.push(button(label, *style));
    }
    page.sections.push(PageSection::Agent {
        research: None,
        stage: crate::feature::Stage::PlanReview,
        icon: if writing {
            AgentIcon::Claude
        } else {
            AgentIcon::Codex
        },
        name: agent.into(),
        dot,
        status: status.into(),
        tail: Vec::new(),
        buttons: vec![if writing { 0 } else { 1 }],
        picks: Vec::new(),
        model: None,
        effort: None,
        waits: false,
    });
    let (words, lines, decided) = match writing {
        true => (
            "4 accepted \u{b7} 1 rejected \u{b7} 1 citation not found in the code",
            vec![tab_line(
                crate::features::stages::review_cards::SUGGESTIONS_WRITING,
                CheckTone::Note,
            )],
            5,
        ),
        false => (
            "2 to decide \u{b7} 2 accepted \u{b7} 1 rejected \u{b7} 1 citation not found in the code",
            Vec::new(),
            3,
        ),
    };
    // Each card as the page makes it, its buttons among the page's: while
    // deciding, by where it stands; while the final plan is written, only to
    // look. Opened as the fixture shows them, the rejected one closed.
    use crate::feature::plan_review::{Evidence, Kind, Placed, Source, State, Suggestion};
    use crate::feature::review_import::Severity;
    use crate::features::stages::review_cards::{CardPage, Item, item_buttons, item_card};
    let standing = |state| if writing { State::Accepted } else { state };
    let suggestion = |id: &str, severity, kind, plan: &str, title: &str, state| Suggestion {
        id: id.into(),
        severity,
        kind,
        plan: plan.into(),
        title: title.into(),
        state,
        run: 1,
        placed: Some(Placed::Heading(1)),
        ..Suggestion::default()
    };
    let cited = |file: &str, line, found| Evidence {
        repo: "api".into(),
        file: file.into(),
        line,
        quote: String::new(),
        found: Some(found),
    };
    let suggestions = [
        Suggestion {
            source: Source::You,
            change: "Milestone 2 says the lockout message names the wait, not the reason.".into(),
            ..suggestion(
                "u1",
                Severity::Medium,
                Kind::Gap,
                "",
                "Say how a locked account is told apart from a wrong password",
                State::Accepted,
            )
        },
        Suggestion {
            why: "Everyone signed in before the change is signed out at once, and the sessions \
                  table keeps rows nobody reads."
                .into(),
            evidence: vec![
                cited("src/session.rs", 42, true),
                cited("src/store.rs", 118, false),
            ],
            change: "Add a step to Milestone 1 that carries the old sessions over, with a test."
                .into(),
            ..suggestion(
                "r1-1",
                Severity::High,
                Kind::Gap,
                "Milestone 1 \u{b7} Sign in",
                "No milestone moves the old sessions over",
                standing(State::Open),
            )
        },
        Suggestion {
            why: "A restart forgets every count, so five tries become five per restart.".into(),
            my_change: Some("Keep the count in the users table, cleared on a good sign-in.".into()),
            note: "Only the count: the timestamps can stay in memory.".into(),
            ..suggestion(
                "r1-2",
                Severity::Medium,
                Kind::Risk,
                "Milestone 2 \u{b7} Lock out",
                "The lockout clock lives in memory",
                State::Accepted,
            )
        },
        Suggestion {
            reason: "the code picks it, the plan needn't".into(),
            ..suggestion(
                "r1-3",
                Severity::Low,
                Kind::EdgeCase,
                "Milestone 1 \u{b7} Sign in",
                "Name the hash in the plan",
                State::Rejected,
            )
        },
        Suggestion {
            why: "The plan doesn't say, and the mailer isn't set up in this repository.".into(),
            note: match writing {
                true => "Not yet: a line in the log is enough for now.".into(),
                false => String::new(),
            },
            ..suggestion(
                "r1-4",
                Severity::Low,
                Kind::Question,
                "Milestone 2 \u{b7} Lock out",
                "Should a locked account get an email?",
                standing(State::Open),
            )
        },
    ];
    let mut cards = Vec::new();
    for s in &suggestions {
        let item = Item::Suggestion(s);
        let on = CardPage {
            decides: !writing,
            posts: false,
        };
        let actions = item_buttons(item, on);
        let mut card = item_card(item, false, &actions, false);
        let at = page.buttons.len();
        (card.buttons.iter_mut().chain(&mut card.comment_buttons)).for_each(|b| *b += at);
        page.buttons.extend(actions.into_iter().map(|(b, _)| b));
        card.collapsed = s.state == State::Rejected;
        cards.push(card);
    }
    // A question's comment is its answer: being written, the field is
    // empty and says so.
    let answering = &mut cards[4];
    answering.field_hint = "Your answer";
    if !writing {
        answering.field = Some(crate::ui::text_field::Line::default());
        answering.selected = true;
    }
    let want_all = (!writing).then_some("Accept all open");
    review_sections(
        &mut page,
        "Suggestions",
        (decided, 5),
        words,
        lines,
        want_all,
        cards,
    );
    view.page = page;
    view.hints = match writing {
        true => vec![
            ("Up / Down", "suggestion"),
            ("Enter", "show in plan"),
            ("Esc", "back"),
        ],
        false => vec![
            ("Enter", "save and accept"),
            ("Shift+Enter", "new line"),
            ("Ctrl+Shift+Del", "discard"),
            ("Esc", "keep draft"),
        ],
    }
    .into_iter()
    .map(|(k, w)| (k.to_owned(), w.to_owned()))
    .collect();
    if writing {
        let first = view.page.sections.iter_mut().find_map(|s| match s {
            PageSection::Finding(card) => Some(card),
            _ => None,
        });
        if let Some(card) = first {
            card.selected = true;
        }
    }
    view
}

/// Plan review once the final plan is written: its card and text first,
/// the suggestions it came from under them.
pub(super) fn tab_plan_review_final() -> crate::chrome::FeatureTabView {
    use crate::chrome::{CheckTone, PageSection};
    let mut view = tab_plan_review(true);
    let agent = (view.page.sections.iter())
        .position(|s| matches!(s, PageSection::Agent { .. }))
        .map_or(0, |i| i + 1);
    let plan = [
        PageSection::File {
            name: "plan-final.md".into(),
            state: tab_line("ready for review", CheckTone::Blocker),
            buttons: Vec::new(),
        },
        PageSection::Doc {
            name: "plan-final.md".into(),
            blocks: std::sync::Arc::new(doc_blocks()),
            here: true,
        },
    ];
    view.page.sections.splice(agent..agent, plan);
    view
}

/// The finding dialog rejecting a suggestion, nothing typed yet.
pub(super) fn finding_dialog_reject() -> crate::chrome::FindingDialogView {
    let w = crate::feature::review_items::words(crate::feature::review_items::ItemOf::Suggestion);
    crate::chrome::FindingDialogView {
        title: format!("{} r1-1", w.refuse_verb),
        about: "No milestone moves the old sessions over".into(),
        fields: vec![crate::chrome::FindingFieldView {
            label: "Why?",
            line: crate::ui::text_field::Line::default(),
            placeholder: w.why_hint,
            rows: 4,
        }],
        focus: 0,
        action: w.refuse_verb,
        cancel: "Cancel",
        error: None,
        hover: None,
        keys: vec![("Shift+Enter", "new line"), ("Esc", "close")],
        shot: None,
    }
}

/// The approved plan in its Suggestions tab, each suggestion flagged on the
/// line it applies to: one to decide with the cursor on it (its buttons in
/// the suggestion's words), one accepted in the user's words with their
/// comment under it, one rejected, and the user's own over the whole file.
pub(super) fn doc_suggestions() -> crate::chrome::ReposView {
    use crate::chrome::{DetailRow, FindingHead, Hint, ReposButton, RowMark, Tone};
    use crate::git::diff::LineKind::Added;
    let mut view = doc_tab(1, 1.0, false);
    // Only Review: the plan is approved, and only read here.
    view.modes = None;
    let hint = |button: ReposButton, label: &str, key: &str| Hint {
        button,
        label: label.into(),
        key: key.into(),
        disabled: None,
        style: Default::default(),
    };
    let text = |number: usize, text: &str| {
        DetailRow::Line(crate::git::diff::Line {
            kind: Added,
            text: text.into(),
            raw: None,
            number,
            old: 0,
            words: Vec::new(),
            syntax: Vec::new(),
        })
    };
    let head = |severity: &str, state: Option<&str>, tone, place: &str| DetailRow::CommentHead {
        who: "Plan review",
        finding: Some(FindingHead {
            severity: severity.into(),
            state: state.map(Into::into),
            tone,
        }),
        place: place.into(),
        within: None,
    };
    let said = |text: &str, last, tone| DetailRow::Comment {
        text: text.into(),
        first: false,
        last,
        tone,
        within: None,
    };
    view.title = "Review in plan \u{b7} plan.md".into();
    view.summary =
        "\u{201c}Log in with a password\u{201d} \u{b7} 1 to decide \u{b7} 2 accepted \u{b7} 1 rejected"
            .into();
    view.hints = vec![
        hint(ReposButton::Comment, "comment on the suggestion", "c"),
        hint(ReposButton::CopyLines, "copy", "Ctrl+C"),
        hint(
            ReposButton::NextComment,
            "next, previous suggestion",
            "] / [",
        ),
        hint(ReposButton::Approve, "write final plan", "Ctrl+Enter"),
        hint(ReposButton::Help, "keys", "F1"),
        hint(ReposButton::Close, "back", "Esc"),
    ];
    view.detail.title = "plan.md \u{b7} 8 lines".into();
    view.detail.title_buttons = vec![
        hint(ReposButton::PrevComment, "Previous suggestion", ""),
        hint(ReposButton::NextComment, "Next suggestion", ""),
        hint(ReposButton::Approve, "Write final plan", "Ctrl+Enter"),
    ];
    crate::chrome::mark_primary(&mut view.detail.title_buttons);
    view.detail.rows = vec![
        DetailRow::CommentHead {
            who: "Your suggestion",
            finding: None,
            place: "your suggestion 1 of 1".into(),
            within: None,
        },
        said(
            "Say how a locked account is told apart from a wrong password",
            false,
            None,
        ),
        said("Gap \u{b7} not placed in the plan", false, None),
        said(
            "Change: Milestone 2 says the lockout message names the wait, not the reason.",
            true,
            None,
        ),
        text(1, "# Plan: log in with a password"),
        text(2, ""),
        text(3, "## Milestone 1 \u{b7} Sign in"),
        text(
            4,
            "Add the login form, and check the password against the stored hash.",
        ),
        head("high", None, Tone::Error, "suggestion 1 of 3"),
        said(
            "No milestone moves the old sessions over",
            false,
            Some(Tone::Error),
        ),
        said(
            "Gap \u{b7} Milestone 1 \u{b7} Sign in",
            false,
            Some(Tone::Error),
        ),
        said(
            "Everyone signed in before the change is signed out at once.",
            false,
            Some(Tone::Error),
        ),
        said(
            "Change: Add a step to Milestone 1 that carries the old sessions over, with a test.",
            false,
            Some(Tone::Error),
        ),
        said(
            "api/src/store.rs:118 sessions.clear() (not found in the code)",
            true,
            Some(Tone::Error),
        ),
        text(5, ""),
        text(6, "## Milestone 2 \u{b7} Lock out"),
        text(
            7,
            "After five tries the account waits a minute, and says for how long.",
        ),
        head(
            "medium",
            Some("accepted"),
            Tone::Medium,
            "suggestion 2 of 3",
        ),
        said(
            "The lockout clock lives in memory",
            false,
            Some(Tone::Medium),
        ),
        said(
            "Your change: Keep the count in the users table, cleared on a good sign-in.",
            true,
            Some(Tone::Medium),
        ),
        DetailRow::CommentHead {
            who: "Your comment",
            finding: None,
            place: String::new(),
            within: Some(Tone::Medium),
        },
        DetailRow::Comment {
            text: "Only the count: the timestamps can stay in memory.".into(),
            first: false,
            last: true,
            tone: None,
            within: Some(Tone::Medium),
        },
        head("low", Some("rejected"), Tone::Muted, "suggestion 3 of 3"),
        said("Name the hash in the plan", false, Some(Tone::Muted)),
        said(
            "Rejected: the code picks it, the plan needn't",
            true,
            Some(Tone::Muted),
        ),
        text(8, "Tests cover both milestones."),
    ];
    let on = 8;
    view.detail.marks = (0..view.detail.rows.len())
        .map(|r| RowMark {
            selected: r == on,
            top: r == on,
            bottom: r == on,
            noted: false,
        })
        .collect();
    view.detail.row_buttons = vec![
        (on, hint(ReposButton::FixFinding, "Accept", "f")),
        (
            on,
            hint(ReposButton::DismissFinding, "Reject\u{2026}", "Del"),
        ),
        (on, hint(ReposButton::Comment, "Comment", "c")),
        (
            on,
            hint(ReposButton::EditFix, "Edit change\u{2026}", "Shift+E"),
        ),
    ];
    view.detail.ticks = vec![(0.0, false), (0.3, true), (0.66, false), (0.86, false)];
    view.detail.part = 0.0;
    view.detail.first = 0;
    view.detail.total = view.detail.rows.len();
    view.detail.caret = None;
    view
}

/// Plan review's surface `i`: the tab with its cards, scrolled to the
/// question, while the plan is written, and with the final plan; its
/// suggestions in the doc tab, wide and narrow; the dialog rejecting one;
/// and a chat's plan in the doc tab.
pub(super) fn plan_review_surface(
    painter: &Painter,
    theme: Theme,
    scale: f64,
    i: usize,
) -> (MemoryRenderBuffer, usize) {
    let tab = |view: &crate::chrome::FeatureTabView, w: i32| {
        tab_surface(painter, &placed(view.clone()), w, theme, scale)
    };
    let doc = |view: &crate::chrome::ReposView, w: i32| {
        (
            doc_tab_buffer(painter, view, w, theme, scale),
            shadowed(w, scale),
        )
    };
    match i {
        0 => tab(&tab_plan_review(false), 1180),
        // Scrolled to the question being answered, and the run's card.
        1 => {
            let mut view = tab_plan_review(false);
            view.scroll[crate::chrome::TabColumn::Page as usize] = 560.0;
            tab(&view, 860)
        }
        2 => tab(&tab_plan_review(true), 1180),
        6 => tab(&tab_plan_review_final(), 1180),
        7 => doc(&doc_chat_plan(), 1180),
        3 => doc(&doc_suggestions(), 1180),
        4 => doc(&doc_suggestions(), 850),
        _ => finding_dialog_surface(painter, &finding_dialog_reject(), theme, scale),
    }
}

/// The pane the criteria strip floats over.
pub(super) const STRIP_PANE: (i32, i32) = (1000, 640);

/// The criteria strip over a sandbox's app: its row, its steps shown with
/// the pointer on Pass, a note being written with a screenshot and the
/// keys, a failure being fixed with its note, folded to its chip, and a
/// comment of the user's own with its six buttons.
pub(super) fn strip_views() -> [crate::chrome::CriteriaStripView; 7] {
    use crate::chrome::{ButtonStyle, CriteriaStripView, StripHit, StripTag};
    let plain = |label: &str| (label.to_owned(), ButtonStyle::Plain);
    let row = CriteriaStripView {
        pane: Rect::new((0, 0).into(), STRIP_PANE.into()),
        folded: false,
        open: false,
        place: "AC-3 \u{b7} 3/7".into(),
        title: "Rows save on edit".into(),
        tag: StripTag::NotRun,
        state: String::new(),
        steps: vec![
            "Given two rows in the table".into(),
            "When I edit both and press Save".into(),
            "Then both rows show the new values after a reload".into(),
        ],
        note: String::new(),
        field: None,
        shots: String::new(),
        buttons: vec![plain("Pass"), plain("Fail\u{2026}")],
        steps_through: true,
        passed: false,
        hover: None,
        keys: false,
        hints: Vec::new(),
    };
    let hint = |k: &str, w: &str| (k.to_owned(), w.to_owned());
    let open = CriteriaStripView {
        open: true,
        hover: Some(StripHit::Button(0)),
        keys: true,
        hints: vec![
            hint("Space", "pass"),
            hint("F", "fail\u{2026}"),
            hint("Up / Down", "step"),
            hint("P", "show passed"),
            hint("C", "add issue\u{2026}"),
            hint("S", "select on page"),
            hint("Esc", "back"),
            hint("Ctrl+O", "page"),
            hint("Alt+Down", "fold"),
            hint("Alt+C", "screenshot"),
        ],
        ..row.clone()
    };
    let mut note = Line::default();
    note.text = "the second row reverts after a reload".into();
    note.caret = note.text.len();
    note.anchor = note.caret;
    let writing = CriteriaStripView {
        open: true,
        field: Some(note),
        shots: "1 screenshot".into(),
        keys: true,
        hints: vec![
            hint("Enter", "save"),
            hint("Shift+Enter", "new line"),
            hint("Esc", "keep draft"),
            hint("Ctrl+Shift+Del", "discard"),
            hint("Alt+C", "screenshot"),
        ],
        ..row.clone()
    };
    let failed = CriteriaStripView {
        open: true,
        // Stepping through passed criteria too: its check button on.
        passed: true,
        tag: StripTag::Failed,
        state: crate::feature::review_import::sent_word(false, false).into(),
        note: "the second row reverts after a reload".into(),
        buttons: vec![
            ("Edit note\u{2026}".into(), ButtonStyle::Quiet),
            plain("Pass"),
            ("Fail".into(), ButtonStyle::Failed),
        ],
        ..row.clone()
    };
    let chip = CriteriaStripView {
        folded: true,
        tag: StripTag::Passed,
        ..row.clone()
    };
    let quiet = |label: &str| (label.to_owned(), ButtonStyle::Quiet);
    let comment = CriteriaStripView {
        open: true,
        place: "T1 \u{b7} 8/8".into(),
        title: "Header row is too dark".into(),
        tag: StripTag::Failed,
        steps: Vec::new(),
        buttons: vec![
            quiet("Edit\u{2026}"),
            plain("Done"),
            ("Not done".into(), ButtonStyle::Failed),
            quiet("Screenshot"),
            quiet("Select on page"),
            quiet("Add issue\u{2026}"),
        ],
        ..row.clone()
    };
    // On a narrow pane its buttons wrap onto a second row.
    let narrow = CriteriaStripView {
        pane: Rect::new((0, 0).into(), (640, STRIP_PANE.1).into()),
        ..comment.clone()
    };
    [row, open, writing, failed, chip, comment, narrow]
}

/// A comment's screenshots on Manual test's page: one small, one whose
/// file is gone. The first is drawn here, the same each time.
pub(super) fn golden_shots() -> Vec<crate::chrome::SheetShot> {
    use resvg::tiny_skia;
    static DRAWN: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    let path = DRAWN.get_or_init(|| {
        let path =
            std::env::temp_dir().join(format!("gerdr-golden-shot-{}.png", std::process::id()));
        let mut pixmap = tiny_skia::Pixmap::new(320, 180).expect("a pixmap");
        pixmap.fill(tiny_skia::Color::from_rgba8(0x30, 0x60, 0xa0, 0xff));
        let bar = tiny_skia::Rect::from_xywh(0.0, 0.0, 320.0, 36.0).expect("a rect");
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(0xf0, 0xf0, 0xf0, 0xff);
        pixmap.fill_rect(bar, &paint, tiny_skia::Transform::identity(), None);
        pixmap
            .save_png(&path)
            .expect("the golden screenshot written");
        path
    });
    let path = path.clone();
    vec![
        crate::chrome::SheetShot {
            size: crate::features::stages::shot_images::size(&path),
            path,
        },
        crate::chrome::SheetShot {
            path: "/nonexistent/T1-2.png".into(),
            size: None,
        },
    ]
}

#[test]
fn a_comments_screenshots_sit_small_under_it_and_a_press_on_one_is_its_hit() {
    use crate::chrome::{PageSection, features::Piece};
    let view = feature_tab_manual_comment();
    let area = Rect::new((0, 0).into(), (1180, TAB_HEIGHT).into());
    let shots = |view: &crate::chrome::FeatureTabView| {
        let layout = crate::chrome::feature_tab_layout(view, area);
        let rects: Vec<Rect> = (layout.pieces.iter().flatten())
            .filter_map(|(r, p)| matches!(p, Piece::Shot(..)).then_some(*r))
            .collect();
        (layout, rects)
    };
    let (layout, small) = shots(&view);
    assert_eq!(small.len(), 2);
    // Side by side, no taller than a thumbnail, the gone one 16:9.
    assert_eq!(small[0].loc.y, small[1].loc.y);
    assert!(small.iter().all(|r| r.size.h <= 72 && r.size.w <= 160));
    assert_eq!((small[1].size.w, small[1].size.h), (128, 72));
    let card = (view.page.sections.iter())
        .filter(|s| matches!(s, PageSection::Finding(_)))
        .count()
        - 1;
    let middle = |r: Rect| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2).into();
    assert_eq!(
        layout.hit(&view, middle(small[1])),
        Some(crate::chrome::FeatureTabHit::Shot(card, 1))
    );
    // Each has a × in its top right corner, inside it, its own hit.
    let crosses: Vec<Rect> = (layout.pieces.iter().flatten())
        .filter_map(|(r, p)| matches!(p, Piece::ShotDelete(..)).then_some(*r))
        .collect();
    assert_eq!(crosses.len(), 2);
    for (x, shot) in crosses.iter().zip(&small) {
        assert!(crate::chrome::inside(*shot, *x), "{x:?} in {shot:?}");
        assert!(x.loc.x + x.size.w > shot.loc.x + shot.size.w / 2);
        assert!(x.loc.y < shot.loc.y + shot.size.h / 2);
    }
    assert_eq!(
        layout.hit(&view, middle(crosses[1])),
        Some(crate::chrome::FeatureTabHit::ShotDelete(card, 1))
    );
}

/// The output the viewer's looks are drawn for.
pub(super) const VIEWER_OUTPUT: (i32, i32) = (1280, 800);

pub(super) fn viewer_views() -> [crate::chrome::ShotViewerView; 2] {
    let shot = golden_shots().remove(0);
    [
        crate::chrome::ShotViewerView {
            path: shot.path,
            size: shot.size,
            title: "T1 \u{b7} Make the settings page look better".into(),
            at: 0,
            of: 2,
            hover: Some(crate::chrome::ShotViewerHit::Next),
        },
        crate::chrome::ShotViewerView {
            path: "/nonexistent/AC-2-1.png".into(),
            size: None,
            title: "AC-2 \u{b7} Export off with no invoices".into(),
            at: 0,
            of: 1,
            hover: None,
        },
    ]
}

/// The Ship sheet of a feature that squashes: its steps, then its commit
/// message, filled with the title and the summary, the caret at its end.
pub(super) fn ship_squash_dialog() -> crate::chrome::FindingDialogView {
    let text = "Faster sidebar\n\nThe sidebar reads Git once per change, not per frame.";
    let mut line = crate::ui::text_field::Line {
        text: text.into(),
        ..Default::default()
    };
    (line.caret, line.anchor) = (text.len(), text.len());
    crate::chrome::FindingDialogView {
        title: "Ship \u{201c}Faster sidebar\u{201d}?".into(),
        about: "From feature/faster-sidebar:\nSquash into main\nPush main".into(),
        fields: vec![crate::chrome::FindingFieldView {
            label: "Commit message",
            line,
            placeholder: "What the commit says",
            rows: 6,
        }],
        focus: 0,
        action: "Ship",
        cancel: "Cancel",
        error: None,
        hover: None,
        keys: vec![("Shift+Enter", "new line"), ("Esc", "close")],
        shot: None,
    }
}

/// Plan review's suggestions, case by case of `plan_review_surface`.
pub(super) fn plan_review_cases() -> Vec<Case> {
    let names = [
        "tab_plan_review_cards_1180",
        "tab_plan_review_cards_860",
        "tab_plan_review_writing_1180",
        "doc_suggestions_1180",
        "doc_suggestions_850",
        "finding_dialog_reject",
        "tab_plan_review_final_1180",
        "doc_chat_plan_1180",
    ];
    (names.into_iter().enumerate())
        .map(|(i, name)| {
            case(name, move |painter, theme, scale| {
                plan_review_surface(painter, theme, scale, i)
            })
        })
        .collect()
}

/// Code review's views in the feature tab.
pub(super) fn review_view_cases() -> Vec<Case> {
    let code = placed(feature_tab_review_code());
    let fixes = placed(feature_tab_review_fixes());
    [
        tab_cases("tab_review_code", code, &[1180, 860]),
        tab_cases("tab_review_fixes", fixes, &[1180, 860]),
        tab_cases(
            "tab_review_ready",
            placed(feature_tab_review_ready()),
            &[1180],
        ),
        tab_cases(
            "tab_review_done",
            placed(feature_tab_review_done()),
            &[1180],
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Verify's check cards.
pub(super) fn check_card_cases() -> Vec<Case> {
    tab_cases("tab_checks", placed(tab_checks()), &[1180, 860])
}

/// The criteria strip, case by case of `strip_views`.
pub(super) fn strip_cases() -> Vec<Case> {
    let names = [
        "strip_row",
        "strip_open",
        "strip_note",
        "strip_failed",
        "strip_chip",
        "strip_comment",
        "strip_comment_narrow",
    ];
    (names.into_iter().enumerate())
        .map(|(i, name)| {
            case(name, move |painter, theme, scale| {
                let view = &strip_views()[i];
                let panel = crate::chrome::criteria_strip_layout(view).panel;
                let buffer = painter.criteria_strip(view, scale, theme.palette());
                (buffer, shadowed(panel.size.w, scale))
            })
        })
        .collect()
}

/// The screenshot viewer's looks: one of two, Next under the pointer; and
/// one whose file is gone.
pub(super) fn viewer_cases() -> Vec<Case> {
    (["viewer", "viewer_gone"].into_iter().enumerate())
        .map(|(i, name)| {
            case(name, move |painter, theme, scale| {
                let size = VIEWER_OUTPUT.into();
                let view = &viewer_views()[i];
                let panel = crate::chrome::shot_viewer_layout(view, size).panel;
                let buffer = painter.shot_viewer(view, size, scale, theme.palette());
                (buffer, shadowed(panel.size.w, scale))
            })
        })
        .collect()
}

/// The Ship sheet with its commit message.
pub(super) fn ship_squash_cases() -> Vec<Case> {
    vec![case("ship_squash_dialog", |painter, theme, scale| {
        finding_dialog_surface(painter, &ship_squash_dialog(), theme, scale)
    })]
}
