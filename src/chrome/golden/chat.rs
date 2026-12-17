//! A pane shown as a chat.

use super::*;

pub(super) fn chat_view(i: usize) -> crate::chrome::ChatView {
    use crate::chat::questions::CardView;
    use crate::chat::{ChatFocus, Reading};
    use crate::chrome::agent_chat::tests::{question, question_ask, screen, ticks, view};
    use crate::chrome::{CardHit, ChatHit, WaitKey};
    let v = view();
    match i {
        0 => crate::chrome::ChatView {
            reading: Reading::Finding,
            items: std::sync::Arc::new(Vec::new()),
            ..v
        },
        1 => crate::chrome::ChatView {
            status: AgentStatus::Idle,
            reading: Reading::Missing(
                "Couldn't find this agent's chat. Its screen still works.".into(),
            ),
            items: std::sync::Arc::new(Vec::new()),
            hover: Some(ChatHit::ShowScreen),
            ..v
        },
        2 => crate::chrome::ChatView {
            context: Some("context 84k / 1M".into()),
            context_over: false,
            compact: true,
            compact_first: false,
            held: false,
            ..v
        },
        3 => crate::chrome::ChatView {
            status: AgentStatus::Blocked,
            waiting: Some(screen()),
            hover: Some(ChatHit::Key(WaitKey::Enter)),
            ..v
        },
        4 => {
            let text = "Looks good. Also log each retry\nwith its wait, at debug";
            crate::chrome::ChatView {
                status: AgentStatus::Idle,
                focus: ChatFocus::Composer,
                hints: crate::chat::footer(ChatFocus::Composer, false, false, false, false, None),
                draft: Line {
                    text: text.into(),
                    caret: text.len(),
                    anchor: text.len(),
                    scroll: 0,
                },
                ..v
            }
        }
        // Picked, a fold hovered, and the commands' steps open.
        5 => {
            let mut unfolded = v.unfolded.clone();
            unfolded.insert(crate::chat::rows::steps_key("t2"));
            crate::chrome::ChatView {
                picked: Some(1),
                hover: Some(ChatHit::Fold(2)),
                unfolded,
                ..v
            }
        }
        // A question of a few, its second choice hovered.
        7 => crate::chrome::ChatView {
            status: AgentStatus::Blocked,
            waiting: Some(question()),
            hover: Some(ChatHit::Key(WaitKey::Digit(2))),
            ..v
        },
        // The `/` menu: the second command picked, the third hovered.
        8 => {
            let text = "/co";
            let row = |name: &str, about: &str| (name.to_owned(), about.to_owned());
            crate::chrome::ChatView {
                status: AgentStatus::Idle,
                focus: ChatFocus::Composer,
                draft: Line {
                    text: text.into(),
                    caret: text.len(),
                    anchor: text.len(),
                    scroll: 0,
                },
                hints: crate::chat::slash_footer(false),
                slash: Some(crate::chrome::SlashView {
                    rows: vec![
                        row("/compact", "Compact the conversation, keeping a summary"),
                        row("/config", "Open the settings"),
                        row("/context", "Show what fills the context"),
                        row("/caveman:compress [file]", ""),
                    ],
                    first: 0,
                    picked: 1,
                }),
                hover: Some(ChatHit::Command(2)),
                ..v
            }
        }
        // Claude's questions on gerdr's card: the last, of several picks,
        // two ticked and Other's words, its keys there.
        9 => {
            let ask = question_ask();
            crate::chrome::ChatView {
                status: AgentStatus::Blocked,
                hints: Vec::new(),
                card: Some(CardView {
                    at: 2,
                    row: 3,
                    picked: [0, 2, 3].into(),
                    other: Line {
                        text: "Kiwi".into(),
                        caret: 4,
                        anchor: 4,
                        scroll: 0,
                    },
                    answered: vec![true, true, true],
                }),
                ask: Some(ask),
                ..v
            }
        }
        // One question of one pick, the second option picked, the third
        // hovered.
        10 => {
            let mut ask = question_ask();
            ask.questions.truncate(1);
            crate::chrome::ChatView {
                status: AgentStatus::Blocked,
                hints: Vec::new(),
                card: Some(CardView {
                    at: 0,
                    row: 1,
                    picked: [1].into(),
                    other: Line::default(),
                    answered: vec![true],
                }),
                ask: Some(ask),
                hover: Some(ChatHit::Card(CardHit::Row(2))),
                ..v
            }
        }
        // The same read off Claude's screen: check boxes, an edge after
        // every row, the first choice hovered.
        11 => crate::chrome::ChatView {
            status: AgentStatus::Blocked,
            waiting: Some(ticks()),
            hover: Some(ChatHit::Key(WaitKey::Digit(1))),
            ..v
        },
        // Claude Code's suggestion in the empty reply box, Left to fill in.
        12 => crate::chrome::ChatView {
            status: AgentStatus::Idle,
            focus: ChatFocus::Composer,
            suggestion: Some("commit this and run the tests".into()),
            hints: crate::chat::footer(ChatFocus::Composer, true, true, false, false, None),
            ..v
        },
        // Claude's modes, in plan mode, another one hovered.
        13 => crate::chrome::ChatView {
            status: AgentStatus::Idle,
            hints: crate::chat::footer(ChatFocus::List, true, false, true, false, None),
            modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
            mode: Some("Plan".into()),
            hover: Some(ChatHit::Mode(0)),
            ..v
        },
        // A side question answered, after the chat's last words, and
        // another the agent answers yet.
        14 | 32 => {
            use crate::chat::btw::{Side, SideState, with_sides};
            let answered = Side {
                question: "what does the retry wait between tries?".into(),
                at: u64::MAX - 1,
                lines: [
                    "It doubles each time, from 200 ms:",
                    "",
                    "- 200 ms",
                    "- 400 ms",
                    "- 800 ms",
                ]
                .map(String::from)
                .to_vec(),
                state: SideState::Answered,
                session: None,
                own: Vec::new(),
            };
            let asked = Side::new("and the most it waits?", u64::MAX);
            let sides = vec![answered.question.clone(), asked.question.clone()];
            // Wide: listed right of the column, the first under the
            // pointer; else behind their button.
            let (rect, hover) = match i {
                32 => (
                    crate::chrome::Rect::new(v.rect.loc, (1400, v.rect.size.h).into()),
                    Some(ChatHit::Side(0)),
                ),
                _ => (v.rect, None),
            };
            crate::chrome::ChatView {
                status: AgentStatus::Working,
                items: with_sides(&v.items, &[answered, asked]),
                // At its end, where they are.
                top: 10_000.0,
                sides,
                rect,
                hover,
                ..v
            }
        }
        // A plan on its card, after the chat's last words: cut, and whole.
        15 | 16 => {
            let text = "# Retry the upload\n\nThe upload gives up on the first error. \
                Retry it with a growing wait.\n\n## Steps\n\n\
                1. Add `retry` to `upload.rs`\n2. Wait 200 ms, then double it\n\
                3. Stop after 5 tries\n4. Log each retry at debug\n\n\
                ## Verification\n\n```sh\ncargo test upload\n```\n\n\
                - Upload to a server that fails twice\n\
                - Check the log\n- Check the wait doubles\n- Check it stops\n";
            let mut items = (*v.items).clone();
            items.push(crate::chat::Item::Plan {
                id: "plan".into(),
                path: Some("/home/u/.claude/plans/retry-upload.md".into()),
                text: text.into(),
                blocks: std::sync::Arc::new(crate::text::markdown::blocks(text)),
                output: None,
            });
            let mut unfolded = v.unfolded.clone();
            if i == 16 {
                unfolded.insert("plan".into());
            }
            crate::chrome::ChatView {
                items: std::sync::Arc::new(items),
                unfolded,
                // At its end, where it is.
                top: 10_000.0,
                ..v
            }
        }
        // Plan mode asks to go ahead: its plan as markdown on the card.
        17 => crate::chrome::ChatView {
            status: AgentStatus::Blocked,
            hints: Vec::new(),
            ask: Some(crate::chrome::agent_chat::tests::plan_ask()),
            ..v
        },
        // The model's button right of Claude's modes, hovered.
        18 => crate::chrome::ChatView {
            status: AgentStatus::Idle,
            hints: crate::chat::footer(ChatFocus::List, true, false, true, true, None),
            modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
            mode: Some("Auto".into()),
            model: Some("Opus 5.5".into()),
            hover: Some(ChatHit::Model),
            ..v
        },
        // Scrolled up past the user's words: the bar of them on top,
        // under the pointer.
        19 => {
            let mut items = (*v.items).clone();
            items.extend((0..6).map(|i| crate::chat::Item::Assistant {
                id: format!("more{i}"),
                at: None,
                blocks: std::sync::Arc::new(crate::text::markdown::blocks(
                    "The wait doubles from 100 ms and stops after three tries.",
                )),
            }));
            crate::chrome::ChatView {
                rect: crate::chrome::Rect::new(v.rect.loc, (v.rect.size.w, 460).into()),
                items: std::sync::Arc::new(items),
                top: 120.0,
                hover: Some(ChatHit::Pinned(0)),
                ..v
            }
        }
        // Before the agent's first message, its link under the pointer.
        20 => crate::chrome::ChatView {
            status: AgentStatus::Idle,
            reading: Reading::Missing(crate::chat::source::NOT_YET.into()),
            items: std::sync::Arc::new(Vec::new()),
            hover: Some(ChatHit::ShowScreen),
            ..v
        },
        // Antigravity's model menu, read off its screen, a row hovered.
        21 => crate::chrome::ChatView {
            status: AgentStatus::Idle,
            hints: crate::chat::picker_footer(true),
            modes: ["Auto", "Plan", "Default", "Edits"]
                .map(String::from)
                .into(),
            mode: Some("Auto".into()),
            model: Some("Gemini 4 Hydrogen".into()),
            picker: Some(crate::chrome::agent_chat::tests::model_menu()),
            hover: Some(ChatHit::Key(WaitKey::Row(3))),
            ..v
        },
        // Two files attached, the first's chip under the pointer, and the
        // `@` menu of the agent's files over them.
        22 => {
            let text = "read @src/ma";
            let row = |name: &str| (name.to_owned(), String::new());
            crate::chrome::ChatView {
                status: AgentStatus::Idle,
                focus: ChatFocus::Composer,
                draft: Line {
                    text: text.into(),
                    caret: text.len(),
                    anchor: text.len(),
                    scroll: 0,
                },
                hints: crate::chat::slash_footer(true),
                slash: Some(crate::chrome::SlashView {
                    rows: vec![
                        row("src/main.rs"),
                        row("src/chat/mod.rs"),
                        row("src/markdown.rs"),
                    ],
                    first: 0,
                    picked: 0,
                }),
                attached: vec![
                    "src/chat/view.rs".into(),
                    "a report with a very long name that is cut short before its end.pdf".into(),
                ],
                hover: Some(ChatHit::Attached(0)),
                ..v
            }
        }
        23 => {
            use crate::chat::Item;
            use crate::text::markdown::DocBlock;
            let row = |cells: &[&str]| cells.iter().map(|c| (*c).into()).collect();
            let small = DocBlock::Table {
                align: Vec::new(),
                rows: vec![
                    row(&["Case", "Reply"]),
                    row(&["Wrong password", "401"]),
                    row(&["Too many tries", "429"]),
                ],
            };
            let wide = DocBlock::Table {
                align: Vec::new(),
                rows: vec![
                    row(&["Stage", "What it does", "Who", "When it is done"]),
                    row(&[
                        "Discover",
                        "Talks it through with you and writes the brief, with what is in and out",
                        "agent",
                        "you approve brief.md",
                    ]),
                    row(&[
                        "Build",
                        "Makes the plan's milestones one by one, commits each, and stops after \
                     each for you to look before it goes on to the next one",
                        "agent",
                        "every milestone is ticked and the code is committed",
                    ]),
                ],
            };
            let said = Item::Assistant {
                id: "tables".into(),
                at: None,
                blocks: std::sync::Arc::new(vec![
                    DocBlock::Para("What each answer is:".into()),
                    small,
                    DocBlock::Para("And the stages:".into()),
                    wide,
                ]),
            };
            crate::chrome::ChatView {
                rect: crate::chrome::Rect::new(v.rect.loc, (1100, v.rect.size.h).into()),
                items: std::sync::Arc::new(vec![said]),
                ..v
            }
        }
        // Claude's effort's button right of its model's, hovered; Compact
        // and the context left of them.
        24 => crate::chrome::ChatView {
            status: AgentStatus::Idle,
            hints: crate::chat::footer(ChatFocus::List, true, false, true, true, Some(false)),
            modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
            mode: Some("Auto".into()),
            model: Some("Opus 5.5".into()),
            effort: Some("high".into()),
            context: Some("context 84k / 1M".into()),
            context_over: false,
            compact: true,
            compact_first: false,
            held: false,
            hover: Some(ChatHit::Effort),
            ..v
        },
        // Claude's models in gerdr's own list, as an agent's menu shows.
        25 => {
            use crate::chat::pick::{List, What};
            let offers = ["Default", "Fable", "Opus", "Sonnet", "Haiku"].map(|name| {
                crate::features::stages::models::Offer {
                    id: name.to_lowercase(),
                    name: name.into(),
                }
            });
            let mut list = List::new(What::Model, offers.into(), Some("opus".into()));
            list.hint = Some("Model for this agent; Claude Code may keep it as its default".into());
            crate::chrome::ChatView {
                status: AgentStatus::Idle,
                hints: crate::chat::picker_footer(false),
                modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
                mode: Some("Auto".into()),
                model: Some("Opus 5.5".into()),
                effort: Some("high".into()),
                picker: Some(std::sync::Arc::new(list.menu())),
                ..v
            }
        }
        // A turn's steps: two folded with their summary open, an edit
        // open, a failed command, an open subagent with its own steps, and
        // a command running.
        26 => {
            use crate::chat::{Item, ToolOut};
            let tool = |id: &str, name: &str, gist: &str, out: Option<(bool, u64)>| Item::Tool {
                id: id.into(),
                name: name.into(),
                gist: gist.into(),
                input: gist.into(),
                output: out.map(|(failed, ms)| ToolOut {
                    text: if failed {
                        "error[E0425]: cannot find `retry`".into()
                    } else {
                        "ok".into()
                    },
                    failed,
                    ms: Some(ms),
                }),
            };
            let said = |id: &str, text: &str| Item::Assistant {
                id: id.into(),
                at: None,
                blocks: std::sync::Arc::new(crate::text::markdown::blocks(text)),
            };
            let edit = v.items.iter().find(|i| i.id() == "e1").cloned();
            let mut items = vec![
                Item::User {
                    id: "u1".into(),
                    at: None,
                    text: "Make the upload retry, then run the tests".into(),
                },
                said("a1", "I'll read the client and its callers first."),
                tool("r1", "Read", "src/upload.rs", Some((false, 30))),
                tool("r2", "Grep", "send(", Some((false, 120))),
            ];
            items.extend(edit);
            items.extend([
                tool("b1", "Bash", "cargo test upload", Some((true, 4100))),
                Item::Subagent {
                    id: "sa".into(),
                    title: "Find every caller of send".into(),
                    items: std::sync::Arc::new(vec![
                        tool("s1", "Grep", "upload::send", Some((false, 80))),
                        tool("s2", "Read", "src/sync.rs", Some((false, 20))),
                    ]),
                    output: Some(ToolOut {
                        text: "Two callers: sync.rs and cli.rs".into(),
                        failed: false,
                        ms: Some(9000),
                    }),
                },
                said("a2", "One test fails: `retry` isn't imported. Fixing it."),
                tool("b2", "Bash", "cargo test upload -- --nocapture", None),
            ]);
            let mut unfolded = v.unfolded.clone();
            unfolded.insert(crate::chat::rows::steps_key("r1"));
            unfolded.insert("sa".into());
            crate::chrome::ChatView {
                status: AgentStatus::Working,
                items: std::sync::Arc::new(items),
                unfolded,
                ..v
            }
        }
        // The reply box with all it can hold: words, two files, the modes,
        // model, effort, context and Compact; and the same, narrow.
        27 | 28 => {
            let text = "Also log each retry with its wait";
            let w = if i == 28 { 380 } else { v.rect.size.w };
            crate::chrome::ChatView {
                rect: crate::chrome::Rect::new(v.rect.loc, (w, v.rect.size.h).into()),
                status: AgentStatus::Idle,
                focus: ChatFocus::Composer,
                hints: crate::chat::footer(
                    ChatFocus::Composer,
                    true,
                    false,
                    true,
                    true,
                    Some(false),
                ),
                draft: Line {
                    text: text.into(),
                    caret: text.len(),
                    anchor: text.len(),
                    scroll: 0,
                },
                attached: vec!["src/upload.rs".into(), "notes/retry plan.md".into()],
                modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
                mode: Some("Auto".into()),
                model: Some("Opus 5.5".into()),
                effort: Some("high".into()),
                context: Some("context 84k / 1M".into()),
                context_over: false,
                compact: true,
                compact_first: false,
                held: false,
                ..v
            }
        }
        // A menu read off Claude's screen with its rule rows, as the
        // terminal draws them.
        29 => {
            let rule = "─".repeat(60);
            let ansi = format!(
                "{rule}\n Switch model?\n Your next response will be slower\n\n\x1b[36m❯ 1. Yes, switch to Haiku 5.5\x1b[0m\n   2. No, go back\n{rule}\n"
            );
            crate::chrome::ChatView {
                status: AgentStatus::Blocked,
                waiting: Some(std::sync::Arc::new(crate::chat::screen::Waiting::of(
                    crate::panes::scrollback::parse_ansi(&ansi),
                ))),
                ..v
            }
        }
        // Cursor's question box, read off its screen: an arrow, check
        // boxes, one ticked, a free answer, inside its box edges.
        30 => {
            let rows = [
                "2. Which fruits? (multi-select)",
                "",
                "    [x] apple",
                "  › [ ] pear",
                "    [ ] Other: (type to answer)",
                "",
                "↑/↓ option · Space select · Enter next/submit · Esc to skip",
            ];
            let text: String = rows.iter().map(|r| format!(" │ {r:<60} │\n")).collect();
            let edge = "─".repeat(62);
            let ansi = format!(" ┌{edge}┐\n{text} └{edge}┘\n");
            crate::chrome::ChatView {
                status: AgentStatus::Blocked,
                waiting: Some(std::sync::Arc::new(crate::chat::screen::Waiting::of(
                    crate::panes::scrollback::parse_ansi(&ansi),
                ))),
                ..v
            }
        }
        // Cursor's approval: an arrow menu whose choices end in their keys.
        31 => {
            let rule = "─".repeat(80);
            let ansi = format!(
                "{rule}\n $  echo hi in .\n\n Run this command?\n Not in allowlist: echo\n  \
                 \x1b[36m→ Run (once) (y)\x1b[0m\n    Add Shell(echo) to allowlist? (tab)\n    \
                 Run Everything (shift+tab)\n    Skip & tell the agent what to do instead (esc or n)\n\n"
            );
            crate::chrome::ChatView {
                status: AgentStatus::Blocked,
                waiting: Some(std::sync::Arc::new(crate::chat::screen::Waiting::of(
                    crate::panes::scrollback::parse_ansi(&ansi),
                ))),
                ..v
            }
        }
        // Past [chat] compact_above: Send compacts first, the context
        // words warn, Send's ▾ under the pointer.
        33 | 35 => {
            let line = |text: &str| Line {
                text: text.into(),
                caret: text.len(),
                anchor: text.len(),
                scroll: 0,
            };
            let view = crate::chrome::ChatView {
                // Wide enough for the context's words beside the buttons.
                rect: crate::chrome::Rect::new(v.rect.loc, (900, v.rect.size.h).into()),
                status: AgentStatus::Idle,
                focus: ChatFocus::Composer,
                hints: crate::chat::footer(
                    ChatFocus::Composer,
                    false,
                    false,
                    true,
                    true,
                    Some(true),
                ),
                draft: line("Now add the retry test"),
                modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
                mode: Some("Auto".into()),
                model: Some("Opus 5.5".into()),
                effort: Some("high".into()),
                context: Some("context 180k / 1M, over 150k".into()),
                context_over: true,
                compact: true,
                compact_first: true,
                held: false,
                hover: Some(ChatHit::SendMore),
                ..v
            };
            if i == 33 {
                return view;
            }
            // Its ▾'s list: the other way to send.
            use crate::chat::pick::{List, What};
            let list = List::new(
                What::Send,
                crate::chat::pick::sends(),
                Some("compact".into()),
            );
            crate::chrome::ChatView {
                hints: crate::chat::picker_footer(false),
                picker: Some(std::sync::Arc::new(list.menu())),
                hover: None,
                ..view
            }
        }
        // A reply held for the compact: Send takes it back.
        34 => crate::chrome::ChatView {
            status: AgentStatus::Working,
            focus: ChatFocus::Composer,
            hints: crate::chat::held_footer(crate::chat::footer(
                ChatFocus::Composer,
                true,
                false,
                true,
                true,
                Some(false),
            )),
            modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
            mode: Some("Auto".into()),
            model: Some("Opus 5.5".into()),
            effort: Some("high".into()),
            context: Some(crate::chat::compact_send::HELD_SAID.into()),
            compact: true,
            held: true,
            ..v
        },
        // Grok's shell ask on gerdr's card: its own answers in its words,
        // allowing once rightmost; those that don't fit behind "›",
        // hovered. Under the reply box, Auto-approve off.
        36 | 37 => {
            let c = |label: &str, kind: &str| crate::chat::live::Choice {
                label: label.into(),
                kind: kind.into(),
            };
            let ask = crate::chat::live::PendingAsk {
                ask: "acp-1".into(),
                tool: "Shell".into(),
                gist: "python3 -c \"print(1+1)\"".into(),
                input: "python3 -c \"print(1+1)\"".into(),
                questions: Vec::new(),
                choices: vec![
                    c("Yes, and don't ask again for bash commands", "allow_always"),
                    c("Yes, proceed", "allow_once"),
                    c("No, and tell Grok what to do differently", "reject_once"),
                    c("No, and don't ask again for this command", "reject_always"),
                ],
                plan: false,
                tui_prompts: true,
                since: std::time::Instant::now(),
            };
            let wide = i == 37;
            let w = if wide { 1100 } else { v.rect.size.w };
            crate::chrome::ChatView {
                rect: crate::chrome::Rect::new(v.rect.loc, (w, v.rect.size.h).into()),
                status: AgentStatus::Blocked,
                ask: Some(ask),
                model: Some("grok-4.7".into()),
                auto_approve: Some("off".into()),
                hover: (!wide).then_some(ChatHit::AskMore),
                ..v
            }
        }
        // Auto-approve on: it warns.
        38 => crate::chrome::ChatView {
            status: AgentStatus::Idle,
            model: Some("grok-4.7".into()),
            auto_approve: Some("on".into()),
            ..v
        },
        // Codex waiting on a question it asked while it works on: no menu
        // to read, its screen and the keys, Shift+← (that opens it) hovered.
        39 => {
            let ansi = "• Working (2m 06s • esc to interrupt)\n\n• Queued follow-up inputs\n  ? \x1b[36m1 question\x1b[0m\n    \x1b[1mshift+←\x1b[0m to answer\n\n› Ask Codex to do anything\n";
            crate::chrome::ChatView {
                status: AgentStatus::Blocked,
                waiting: Some(std::sync::Arc::new(crate::chat::screen::Waiting::of(
                    crate::panes::scrollback::parse_ansi(ansi),
                ))),
                hover: Some(ChatHit::Key(WaitKey::ShiftLeft)),
                ..v
            }
        }
        // A shorter pane, for the list to scroll.
        _ => crate::chrome::ChatView {
            rect: crate::chrome::Rect::new(v.rect.loc, (v.rect.size.w, 460).into()),
            top: 200.0,
            ..v
        },
    }
}

/// A pane shown as a chat, case by case of `chat_view`: still reading it,
/// none found, the chat with its cards (a folded and an unfolded tool, an
/// unfolded edit, a thinking line), the same while the agent waits on the
/// user, a reply being written, an item picked and another hovered,
/// scrolled down, the `/` menu over the reply box, and Claude's questions
/// on gerdr's card (the last of several picks, the keys on Other; one pick
/// of one question, a row hovered) and on its screen (check boxes, an edge
/// after every row), and Claude Code's suggestion in the reply box, the
/// agent's modes under it, side questions (`/btw`) answered and being
/// answered, a plan on its card, cut and whole, plan mode asking to go
/// ahead with it, and the model's button right of the modes, hovered, the
/// user's words kept on top of a list scrolled up past them, and an
/// agent's own model menu in the waiting panel's place, a row hovered, and
/// the agent's tables in a wide pane: one as wide as its words, one
/// reaching out of the column, and Codex's question asked while it works
/// on, waiting with no menu to read.
pub(super) fn chat_cases() -> Vec<Case> {
    let names = [
        "chat_finding",
        "chat_missing",
        "chat",
        "chat_waiting",
        "chat_composer",
        "chat_picked",
        "chat_scrolled",
        "chat_question",
        "chat_slash",
        "chat_question_card",
        "chat_question_radio",
        "chat_question_ticks",
        "chat_suggested",
        "chat_modes",
        "chat_side",
        "chat_plan",
        "chat_plan_open",
        "chat_plan_ask",
        "chat_model",
        "chat_pinned",
        "chat_start",
        "chat_model_menu",
        "chat_files",
        "chat_table",
        "chat_effort",
        "chat_list",
        "chat_turn",
        "chat_composer_full",
        "chat_composer_narrow",
        "chat_waiting_rule",
        "chat_waiting_cursor_question",
        "chat_waiting_cursor_approval",
        "chat_side_wide",
        "chat_compact_first",
        "chat_held",
        "chat_send_list",
        "chat_acp_choices",
        "chat_acp_choices_wide",
        "chat_auto_approve_on",
        "chat_waiting_queued",
    ];
    (names.into_iter().enumerate())
        .map(|(i, name)| {
            case(name, move |painter, theme, scale| {
                let view = chat_view(i);
                let buffer = painter.agent_chat(&view, scale, theme.page_palette());
                (buffer, px(view.rect.size.w, scale))
            })
        })
        .collect()
}

/// A code block's Copy lights while the pointer is on it, and only its
/// own: hovering block 0 of one row changes the chat, any other nothing.
#[test]
fn a_code_blocks_copy_lights_under_the_pointer() {
    use crate::chrome::ChatHit;
    let painter = Painter::new();
    let p = CASES[0].0.page_palette();
    // chat_plan_open
    let mut view = chat_view(16);
    let plain = hash(painter.agent_chat(&view, 1.0, p));
    let mut lit = Vec::new();
    for i in 0..view.items.len() {
        for k in 0..2 {
            view.hover = Some(ChatHit::CopyCode(Some(i), k));
            if hash(painter.agent_chat(&view, 1.0, p)) != plain {
                lit.push((i, k));
            }
        }
    }
    assert!(matches!(lit[..], [(_, 0)]), "{lit:?}");
}
