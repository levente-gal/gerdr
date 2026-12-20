//! An agent's chat for the web's agent tab: its rows as gerdr's chat
//! view has them (`chat::rows`), the tool steps between two things said
//! folded under one counted line (`ChatRow`).

use std::{collections::HashSet, path::Path};

use crate::{
    chat::{
        DiffLine, DiffSide, Item, Source, ToolOut,
        live::Running,
        rows::{self, Row, Summary},
    },
    text::markdown_html,
};

/// How many of a chat's last items the agent page is given.
const CHAT_ITEMS: usize = 80;
/// How much of a tool's output, and how many of an edit's lines, an item
/// on the agent page carries: their ends, past which it says how much more.
const OUT_CHARS: usize = 3000;
const DIFF_LINES: usize = 120;

/// A chat row as the agent tab draws it: the agent's words and its plans
/// as HTML (rendered as a doc is, raw HTML left out), the rest as text it
/// escapes; a steps line and a subagent with their own rows.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ChatRow {
    User { id: String, text: String },
    Assistant { id: String, html: String },
    Thinking { id: String, text: String },
    /// `out` is none while it runs.
    Tool { id: String, name: String, gist: String, out: Option<Out> },
    /// Its first `DIFF_LINES` lines; `cut` the rest.
    Edit { id: String, path: String, lines: Vec<DiffLine>, cut: usize, added: usize, removed: usize, failed: bool },
    Plan { id: String, path: Option<String>, html: String },
    /// `summary.running` shortened as gists are.
    Steps { id: String, summary: Summary, items: Vec<ChatRow> },
    /// `steps` counts all its items; `items` are its end's rows.
    Subagent { id: String, title: String, steps: usize, out: Option<Out>, items: Vec<ChatRow> },
    Note { id: String, text: String },
}

/// A tool's output on the agent tab: its end, past `cut` characters.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Out {
    pub text: String,
    pub cut: usize,
    pub failed: bool,
}

/// `agent`'s chat, as its transcript has it; nothing when it can't be
/// found or read (the page then shows the pane's screen).
// shortcut: reads the transcript's end on each poll; cache by its file's stamp if the phone server shows load.
pub(super) fn pane_chat(pane: &str, source: Result<Source, String>) -> Option<Vec<Item>> {
    (source.and_then(|source| crate::chat::tail::items(source, CHAT_ITEMS)))
        .map_err(|why| tracing::debug!("phone: the chat in pane {pane}: {why}"))
        .ok()
}

/// The end of `text`, `max` chars at most, and how many were left out.
fn text_end(text: &str, max: usize) -> (String, usize) {
    let count = text.chars().count();
    let skip = count.saturating_sub(max);
    (text.chars().skip(skip).collect(), skip)
}

/// A tool's result as the agent page shows it.
fn out_of(out: Option<&ToolOut>) -> Option<Out> {
    out.map(|out| {
        let (text, cut) = text_end(&out.text, OUT_CHARS);
        Out { text, cut, failed: out.failed }
    })
}

/// Chat `items` as the agent page draws them, their last `CHAT_ITEMS`:
/// as gerdr's chat view has their rows, each steps line folded with its
/// items in it; then the tools of `running` (as the agent's hooks said)
/// the items don't hold yet. Gists shorten as the desktop's do, in the
/// agent's folder `cwd` and `home`.
pub(super) fn chat_rows(
    items: &[Item],
    running: &[Running],
    cwd: Option<&Path>,
    home: Option<&Path>,
) -> Vec<ChatRow> {
    let from = items.len().saturating_sub(CHAT_ITEMS);
    let mut out = rows_of(&items[from..], cwd, home);
    let unread = rows::unread(items, running);
    out.extend(unread.iter().map(|r| ChatRow::Tool {
        id: r.call.clone(),
        name: r.name.clone(),
        gist: rows::short_gist(&r.gist, cwd, home),
        out: None,
    }));
    out
}

/// `items` as their rows, all folded.
fn rows_of(items: &[Item], cwd: Option<&Path>, home: Option<&Path>) -> Vec<ChatRow> {
    let rows = rows::rows(items, &HashSet::new());
    let row = |row: &Row| -> Option<ChatRow> {
        if let Some(item) = row.item(items) {
            return Some(item_row(item, cwd, home));
        }
        let steps = row.items(items);
        let mut summary = rows::summary(steps);
        summary.running = summary.running.map(|gist| rows::short_gist(&gist, cwd, home));
        let id = format!("{}:steps", steps.first()?.id());
        let items = steps.iter().map(|item| item_row(item, cwd, home)).collect();
        Some(ChatRow::Steps { id, summary, items })
    };
    rows.iter().filter_map(row).collect()
}

/// One chat item as the agent page draws it.
fn item_row(item: &Item, cwd: Option<&Path>, home: Option<&Path>) -> ChatRow {
    match item {
        Item::User { id, text, .. } => ChatRow::User { id: id.clone(), text: text.clone() },
        Item::Assistant { id, blocks, .. } => ChatRow::Assistant {
            id: id.clone(),
            html: markdown_html::render(&crate::chat::blocks_markdown(blocks)),
        },
        Item::Thinking { id, text } => ChatRow::Thinking { id: id.clone(), text: text_end(text, OUT_CHARS).0 },
        Item::Tool {
            id,
            name,
            gist,
            output,
            ..
        } => ChatRow::Tool {
            id: id.clone(),
            name: name.clone(),
            gist: rows::short_gist(gist, cwd, home),
            out: out_of(output.as_ref()),
        },
        Item::Edit {
            id,
            path,
            diff,
            output,
        } => ChatRow::Edit {
            id: id.clone(),
            path: path.clone(),
            lines: diff.iter().take(DIFF_LINES).cloned().collect(),
            cut: diff.len().saturating_sub(DIFF_LINES),
            added: diff.iter().filter(|l| l.side == DiffSide::Added).count(),
            removed: diff.iter().filter(|l| l.side == DiffSide::Removed).count(),
            failed: output.as_ref().is_some_and(|o| o.failed),
        },
        Item::Plan { id, path, text, .. } => ChatRow::Plan {
            id: id.clone(),
            path: path.clone(),
            html: markdown_html::render(text),
        },
        Item::Subagent {
            id,
            title,
            items,
            output,
        } => {
            // Its own items, folded as the chat's, their end only.
            let own = &items[items.len().saturating_sub(CHAT_ITEMS)..];
            ChatRow::Subagent {
                id: id.clone(),
                title: title.clone(),
                steps: items.len(),
                out: out_of(output.as_ref()),
                items: rows_of(own, cwd, home),
            }
        }
        Item::Note { id, text } => ChatRow::Note { id: id.clone(), text: text.clone() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(id: &str) -> Item {
        Item::User {
            id: id.into(),
            at: None,
            text: "hi <b>".into(),
        }
    }

    fn tool(id: &str, name: &str, gist: &str, out: Option<(&str, bool, u64)>) -> Item {
        Item::Tool {
            id: id.into(),
            name: name.into(),
            gist: gist.into(),
            input: String::new(),
            output: out.map(|(text, failed, ms)| ToolOut {
                text: text.into(),
                failed,
                ms: Some(ms),
            }),
        }
    }

    fn running(call: &str, gist: &str) -> Running {
        Running {
            call: call.into(),
            name: "Bash".into(),
            gist: gist.into(),
            since_ms: 0,
        }
    }

    /// What `row` says, for asserting on.
    fn steps(row: &ChatRow) -> (&str, &Summary, &[ChatRow]) {
        match row {
            ChatRow::Steps { id, summary, items } => (id, summary, items),
            other => panic!("not steps: {other:?}"),
        }
    }

    fn id(row: &ChatRow) -> &str {
        match row {
            ChatRow::User { id, .. }
            | ChatRow::Assistant { id, .. }
            | ChatRow::Thinking { id, .. }
            | ChatRow::Tool { id, .. }
            | ChatRow::Edit { id, .. }
            | ChatRow::Plan { id, .. }
            | ChatRow::Steps { id, .. }
            | ChatRow::Subagent { id, .. }
            | ChatRow::Note { id, .. } => id,
        }
    }

    fn out(row: &ChatRow) -> Option<&Out> {
        match row {
            ChatRow::Tool { out, .. } | ChatRow::Subagent { out, .. } => out.as_ref(),
            other => panic!("no output: {other:?}"),
        }
    }

    #[test]
    fn steps_fold_under_one_counted_line_with_their_items_in_it() {
        let items = vec![
            said("u"),
            tool("a", "Bash", "ls", Some(("ok", false, 1200))),
            tool("b", "Bash", "false", Some(("no", true, 300))),
            tool("c", "Read", "a.rs", Some(("", false, 0))),
            said("v"),
        ];
        let rows = chat_rows(&items, &[], None, None);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        let (id_, s, items) = steps(&rows[1]);
        assert_eq!(id_, "a:steps");
        assert_eq!(s.text, "Ran 2 commands, read 1 file");
        assert_eq!(s.failed, 1, "the failed step is counted");
        assert_eq!(s.ms, 1500);
        assert_eq!(s.running, None);
        let ids: Vec<&str> = items.iter().map(id).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert!(out(&items[1]).unwrap().failed);
    }

    #[test]
    fn a_running_steps_line_says_its_tool_shortened() {
        let items = vec![
            said("u"),
            tool("a", "Bash", "cd /w/p && cargo test /w/p/src /h/x", None),
        ];
        let home = Path::new("/h");
        let rows = chat_rows(&items, &[], Some(Path::new("/w/p")), Some(home));
        let (_, s, items) = steps(&rows[1]);
        assert_eq!(s.running.as_deref(), Some("cargo test src ~/x"));
        assert_eq!(out(&items[0]), None);
    }

    #[test]
    fn a_tool_the_hooks_say_runs_shows_at_the_end_till_the_transcript_holds_it() {
        let items = vec![said("u"), tool("held", "Bash", "ls", None)];
        let rows = chat_rows(
            &items,
            &[running("held", "ls"), running("new", "make")],
            None,
            None,
        );
        assert_eq!(rows.len(), 3, "{rows:#?}");
        let last = ChatRow::Tool {
            id: "new".into(),
            name: "Bash".into(),
            gist: "make".into(),
            out: None,
        };
        assert_eq!(rows[2], last);
    }

    #[test]
    fn a_subagents_own_items_nest_under_it_folded_their_end_only() {
        let mut own: Vec<Item> = (0..CHAT_ITEMS)
            .map(|n| tool(&format!("s{n}"), "Read", "a.rs", Some(("", false, 0))))
            .collect();
        own.insert(0, said("first"));
        own.push(said("last"));
        let items = vec![
            said("u"),
            Item::Subagent {
                id: "sub".into(),
                title: "Look around".into(),
                items: own.into(),
                output: Some(ToolOut {
                    text: "found it".into(),
                    failed: false,
                    ms: None,
                }),
            },
        ];
        let rows = chat_rows(&items, &[], None, None);
        let ChatRow::Subagent {
            title,
            steps: count,
            out,
            items,
            ..
        } = &rows[1]
        else {
            panic!("{rows:#?}");
        };
        assert_eq!(title, "Look around");
        assert_eq!(*count, CHAT_ITEMS + 2);
        assert_eq!(out.as_ref().map(|o| o.text.as_str()), Some("found it"));
        assert_eq!(items.len(), 2, "{items:#?}");
        let (_, s, _) = steps(&items[0]);
        assert_eq!(s.text, format!("Read {} files", CHAT_ITEMS - 1), "its first words fall past the cap");
        assert_eq!(id(&items[1]), "last");
    }

    #[test]
    fn long_output_and_diffs_are_cut_to_their_ends() {
        let long = "x".repeat(OUT_CHARS + 5);
        let items = vec![
            said("u"),
            tool("t", "Bash", "ls", Some((&long, true, 0))),
            Item::Edit {
                id: "e".into(),
                path: "a.rs".into(),
                diff: (0..DIFF_LINES + 2)
                    .map(|_| DiffLine {
                        side: DiffSide::Added,
                        text: "x".into(),
                    })
                    .collect(),
                output: None,
            },
        ];
        let rows = chat_rows(&items, &[], None, None);
        let user = ChatRow::User { id: "u".into(), text: "hi <b>".into() };
        assert_eq!(rows[0], user, "the page escapes it");
        let (_, _, steps_in) = steps(&rows[1]);
        let out = out(&steps_in[0]).unwrap();
        assert_eq!(out.cut, 5);
        assert!(out.failed);
        assert_eq!(out.text.len(), OUT_CHARS);
        let ChatRow::Edit { lines, cut, added, .. } = &rows[2] else {
            panic!("an edit stands apart: {rows:#?}");
        };
        assert_eq!(lines.len(), DIFF_LINES);
        assert_eq!(*cut, 2);
        assert_eq!(*added, DIFF_LINES + 2);
        let many: Vec<Item> = (0..CHAT_ITEMS + 3)
            .map(|n| Item::Note {
                id: n.to_string(),
                text: String::new(),
            })
            .collect();
        let last = chat_rows(&many, &[], None, None);
        assert_eq!(last.len(), CHAT_ITEMS);
        assert_eq!(id(&last[0]), "3", "the end of the chat is kept");
    }
}
