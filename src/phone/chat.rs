//! An agent's chat for the phone's agent page: its rows as gerdr's chat
//! view has them (`chat::rows`), the tool steps between two things said
//! folded under one counted line, as JSON the page only paints.

use std::{collections::HashSet, path::Path};

use serde_json::{Value, json};

use crate::{
    chat::{
        DiffSide, Item, Source, ToolOut,
        live::Running,
        rows::{self, Row},
    },
    text::markdown_html,
};

/// How many of the user's last words the agent page is given.
pub(super) const SAID: usize = 30;

/// How many of a chat's last items the agent page is given.
const CHAT_ITEMS: usize = 80;
/// How much of a tool's output, and how many of an edit's lines, an item
/// on the agent page carries: their ends, past which it says how much more.
const OUT_CHARS: usize = 3000;
const DIFF_LINES: usize = 120;

/// `agent`'s chat, as its transcript has it; nothing when it can't be
/// found or read (the page then shows the pane's screen).
// shortcut: reads the transcript's end on each poll; cache by its file's stamp if the phone server shows load.
pub(super) fn pane_chat(pane: &str, source: Result<Source, String>) -> Option<Vec<Item>> {
    (source.and_then(|source| crate::chat::tail::items(source, CHAT_ITEMS)))
        .map_err(|why| tracing::debug!("phone: the chat in pane {pane}: {why}"))
        .ok()
}

/// What the user said in `items`, oldest first.
pub(super) fn said_in(items: &[Item]) -> Vec<String> {
    let said = items.iter().filter_map(|item| match item {
        Item::User { text, .. } => Some(text.clone()),
        _ => None,
    });
    said.collect()
}

/// The end of `text`, `max` chars at most, and how many were left out.
fn text_end(text: &str, max: usize) -> (String, usize) {
    let count = text.chars().count();
    let skip = count.saturating_sub(max);
    (text.chars().skip(skip).collect(), skip)
}

/// A tool's result as the agent page shows it.
fn out_json(out: Option<&ToolOut>) -> Value {
    out.map_or(Value::Null, |out| {
        let (text, cut) = text_end(&out.text, OUT_CHARS);
        json!({ "text": text, "cut": cut, "failed": out.failed })
    })
}

/// Chat `items` as the agent page draws them, their last `CHAT_ITEMS`:
/// as gerdr's chat view has their rows, each steps line folded with its
/// items in it; then the tools of `running` (as the agent's hooks said)
/// the items don't hold yet. Gists shorten as the desktop's do, in the
/// agent's folder `cwd` and `home`.
pub(super) fn chat_json(
    items: &[Item],
    running: &[Running],
    cwd: Option<&Path>,
    home: Option<&Path>,
) -> Vec<Value> {
    let from = items.len().saturating_sub(CHAT_ITEMS);
    let mut out = rows_json(&items[from..], cwd, home);
    let unread = rows::unread(items, running);
    out.extend(unread.iter().map(|r| {
        json!({ "kind": "tool", "id": r.call, "name": r.name,
            "gist": rows::short_gist(&r.gist, cwd, home), "out": null })
    }));
    out
}

/// `items` as their rows, all folded.
fn rows_json(items: &[Item], cwd: Option<&Path>, home: Option<&Path>) -> Vec<Value> {
    let rows = rows::rows(items, &HashSet::new());
    let row = |row: &Row| -> Option<Value> {
        if let Some(item) = row.item(items) {
            return Some(item_json(item, cwd, home));
        }
        let steps = row.items(items);
        let s = rows::summary(steps);
        let running = s.running.map(|gist| rows::short_gist(&gist, cwd, home));
        let id = format!("{}:steps", steps.first()?.id());
        let items: Vec<Value> = steps
            .iter()
            .map(|item| item_json(item, cwd, home))
            .collect();
        Some(
            json!({ "kind": "steps", "id": id, "text": s.text, "ms": s.ms,
            "failed": s.failed, "running": running, "items": items }),
        )
    };
    rows.iter().filter_map(row).collect()
}

/// One chat item as the agent page draws it: the agent's words and its
/// plans as HTML (rendered as a doc is, raw HTML left out), the rest as
/// text it escapes; a subagent with its own rows.
fn item_json(item: &Item, cwd: Option<&Path>, home: Option<&Path>) -> Value {
    match item {
        Item::User { id, text, .. } => json!({ "kind": "user", "id": id, "text": text }),
        Item::Assistant { id, blocks, .. } => json!({ "kind": "assistant", "id": id,
            "html": markdown_html::render(&crate::chat::blocks_markdown(blocks)) }),
        Item::Thinking { id, text } => {
            json!({ "kind": "thinking", "id": id, "text": text_end(text, OUT_CHARS).0 })
        }
        Item::Tool {
            id,
            name,
            gist,
            output,
            ..
        } => json!({ "kind": "tool", "id": id, "name": name,
            "gist": rows::short_gist(gist, cwd, home), "out": out_json(output.as_ref()) }),
        Item::Edit {
            id,
            path,
            diff,
            output,
        } => {
            let side = |line: &crate::chat::DiffLine| match line.side {
                DiffSide::Added => "+",
                DiffSide::Removed => "-",
                DiffSide::Context => " ",
            };
            let shown = diff.iter().take(DIFF_LINES);
            let lines: Vec<Value> = shown.map(|l| json!([side(l), l.text])).collect();
            json!({ "kind": "edit", "id": id, "path": path, "lines": lines,
                "cut": diff.len().saturating_sub(DIFF_LINES),
                "added": diff.iter().filter(|l| l.side == DiffSide::Added).count(),
                "removed": diff.iter().filter(|l| l.side == DiffSide::Removed).count(),
                "failed": output.as_ref().is_some_and(|o| o.failed) })
        }
        Item::Plan {
            id,
            path,
            text,
            output,
            ..
        } => json!({ "kind": "plan", "id": id,
            "path": path, "html": markdown_html::render(text), "done": output.is_some() }),
        Item::Subagent {
            id,
            title,
            items,
            output,
        } => {
            // Its own items, folded as the chat's, their end only.
            let own = &items[items.len().saturating_sub(CHAT_ITEMS)..];
            json!({ "kind": "subagent", "id": id, "title": title, "steps": items.len(),
                "out": out_json(output.as_ref()), "items": rows_json(own, cwd, home) })
        }
        Item::Note { id, text } => json!({ "kind": "note", "id": id, "text": text }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::DiffLine;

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

    #[test]
    fn steps_fold_under_one_counted_line_with_their_items_in_it() {
        let items = vec![
            said("u"),
            tool("a", "Bash", "ls", Some(("ok", false, 1200))),
            tool("b", "Bash", "false", Some(("no", true, 300))),
            tool("c", "Read", "a.rs", Some(("", false, 0))),
            said("v"),
        ];
        let json = chat_json(&items, &[], None, None);
        assert_eq!(json.len(), 3, "{json:#?}");
        let steps = &json[1];
        assert_eq!(steps["kind"], "steps");
        assert_eq!(steps["id"], "a:steps");
        assert_eq!(steps["text"], "Ran 2 commands, read 1 file");
        assert_eq!(steps["failed"], 1, "the failed step is counted");
        assert_eq!(steps["ms"], 1500);
        assert_eq!(steps["running"], Value::Null);
        let ids: Vec<&str> = (steps["items"].as_array().unwrap().iter())
            .filter_map(|i| i["id"].as_str())
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(steps["items"][1]["out"]["failed"], true);
    }

    #[test]
    fn a_running_steps_line_says_its_tool_shortened() {
        let items = vec![
            said("u"),
            tool("a", "Bash", "cd /w/p && cargo test /w/p/src /h/x", None),
        ];
        let home = Path::new("/h");
        let json = chat_json(&items, &[], Some(Path::new("/w/p")), Some(home));
        assert_eq!(json[1]["running"], "cargo test src ~/x");
        assert_eq!(json[1]["items"][0]["out"], Value::Null);
    }

    #[test]
    fn a_tool_the_hooks_say_runs_shows_at_the_end_till_the_transcript_holds_it() {
        let items = vec![said("u"), tool("held", "Bash", "ls", None)];
        let json = chat_json(
            &items,
            &[running("held", "ls"), running("new", "make")],
            None,
            None,
        );
        assert_eq!(json.len(), 3, "{json:#?}");
        let last = &json[2];
        assert_eq!(last["kind"], "tool");
        assert_eq!(last["id"], "new");
        assert_eq!(last["gist"], "make");
        assert_eq!(last["out"], Value::Null);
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
        let json = chat_json(&items, &[], None, None);
        let sub = &json[1];
        assert_eq!(sub["kind"], "subagent");
        assert_eq!(sub["title"], "Look around");
        assert_eq!(sub["steps"], CHAT_ITEMS + 2);
        assert_eq!(sub["out"]["text"], "found it");
        let rows = sub["items"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{rows:#?}");
        assert_eq!(
            rows[0]["kind"], "steps",
            "its first words fall past the cap"
        );
        assert_eq!(rows[0]["text"], format!("Read {} files", CHAT_ITEMS - 1));
        assert_eq!(rows[1]["id"], "last");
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
        let json = chat_json(&items, &[], None, None);
        assert_eq!(json[0]["kind"], "user");
        assert_eq!(json[0]["text"], "hi <b>", "the page escapes it");
        let out = &json[1]["items"][0]["out"];
        assert_eq!(out["cut"], 5);
        assert_eq!(out["failed"], true);
        assert_eq!(out["text"].as_str().map(str::len), Some(OUT_CHARS));
        assert_eq!(json[2]["kind"], "edit", "an edit stands apart");
        assert_eq!(json[2]["lines"].as_array().map(Vec::len), Some(DIFF_LINES));
        assert_eq!(json[2]["cut"], 2);
        assert_eq!(json[2]["added"], DIFF_LINES + 2);
        assert_eq!(said_in(&items), ["hi <b>"]);
        let many: Vec<Item> = (0..CHAT_ITEMS + 3)
            .map(|n| Item::Note {
                id: n.to_string(),
                text: String::new(),
            })
            .collect();
        let last = chat_json(&many, &[], None, None);
        assert_eq!(last.len(), CHAT_ITEMS);
        assert_eq!(last[0]["id"], "3", "the end of the chat is kept");
    }
}
