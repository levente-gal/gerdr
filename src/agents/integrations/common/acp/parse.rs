//! The ACP host's log read as a chat (see `acp`'s table). A line whose `id`
//! was read before stands for the same item: an answer's text goes on, a
//! tool call or the plan is as the line says now.

use std::{collections::HashMap, sync::Arc};

use serde_json::{Value, json};

use crate::{
    chat::{Item, ToolOut},
    agents::integrations::{
        Parser,
        common::build::{
            Builder, INTERRUPTED, arg_gist, cap, capped, change, input_text, plan_item,
        },
    },
    text::markdown,
};

/// What a reader of the host's log keeps of its own.
#[derive(Default)]
pub(crate) struct AcpLog {
    /// Each item's place, by its id.
    at: HashMap<String, usize>,
    /// The text of answers and thinking so far, by id.
    texts: HashMap<String, String>,
    /// Each tool call as its lines say so far, by id: a line holds what
    /// changed.
    tools: HashMap<String, Value>,
    model: Option<String>,
}

impl Parser for AcpLog {
    fn line(&mut self, b: &mut Builder, line: &Value) {
        let id = (line["id"].as_str()).map_or_else(|| format!("line{}", b.lines), str::to_owned);
        let at = line["at"].as_u64();
        if let Some(text) = line["user"].as_str() {
            let text = text.to_owned();
            self.set(b, Item::User { id, at, text });
        } else if let Some(more) = line["say"].as_str() {
            let text = self.text(&id, more);
            let blocks = Arc::new(markdown::blocks(&text));
            self.set(b, Item::Assistant { id, at, blocks });
        } else if let Some(more) = line["think"].as_str() {
            let text = self.text(&id, more).trim().to_owned();
            if !text.is_empty() {
                self.set(b, Item::Thinking { id, text });
            }
        } else if let Some(changed) = line["tool"].as_object() {
            let tool = self.tools.entry(id.clone()).or_insert_with(|| json!({}));
            for (k, v) in changed {
                tool[k] = v.clone();
            }
            let item = tool_item(id, tool);
            self.set(b, item);
        } else if let Some(entries) = line["plan"].as_array() {
            self.set(b, plan_item(id, None, &plan_md(entries)));
        } else if line["stop"].as_str() == Some("cancelled") {
            let text = INTERRUPTED.to_owned();
            self.set(b, Item::Note { id, text });
        } else if let Some(note) = line["note"].as_str() {
            let text = note.to_owned();
            self.set(b, Item::Note { id, text });
        } else if let Some(model) = line["model"].as_str() {
            self.model = Some(model.to_owned());
        }
    }

    fn model(&self) -> Option<String> {
        self.model.clone()
    }
}

impl AcpLog {
    /// Item `item` in its place: where its id was, else after the rest.
    fn set(&mut self, b: &mut Builder, item: Item) {
        let index = self.at.get(item.id()).copied();
        match index.filter(|&i| b.items.get(i).is_some_and(|it| it.id() == item.id())) {
            Some(i) => b.items[i] = item,
            None => {
                self.at.insert(item.id().to_owned(), b.items.len());
                b.push(item);
            }
        }
    }

    /// The text of `id` with `more` added.
    fn text(&mut self, id: &str, more: &str) -> String {
        let text = self.texts.entry(id.to_owned()).or_default();
        text.push_str(more);
        text.clone()
    }
}

/// A tool call's item: a plan Cursor made, an edit when it holds a
/// change, else a tool.
fn tool_item(id: String, tool: &Value) -> Item {
    let input = &tool["input"];
    if input["_toolName"] == "createPlan"
        && let Some(plan) = input["plan"].as_str().filter(|p| !p.trim().is_empty())
    {
        return plan_item(id, None, plan);
    }
    let output = match tool["status"].as_str() {
        Some(status @ ("completed" | "failed")) => Some(ToolOut {
            text: cap(tool["out"].as_str().unwrap_or_default()),
            failed: status == "failed",
            ms: None,
        }),
        _ => None,
    };
    let diff = (tool["diff"].as_array()).and_then(|d| d.first());
    if let Some(path) = diff.and_then(|d| d["path"].as_str()) {
        let (old, new) = (diff.map(|d| &d["old"]), diff.map(|d| &d["new"]));
        let old = file_text(old.and_then(Value::as_str).unwrap_or_default());
        let new = file_text(new.and_then(Value::as_str).unwrap_or_default());
        let (old, new) = changed_lines(old, new);
        return Item::Edit {
            id,
            path: path.to_owned(),
            diff: capped(change(&old, &new)),
            output,
        };
    }
    let title = tool["title"].as_str().unwrap_or_default();
    let input = &tool["input"];
    let gist = match arg_gist(input) {
        gist if gist.is_empty() => title.trim_matches('`').to_owned(),
        gist => gist,
    };
    Item::Tool {
        id,
        name: tool_name(tool["kind"].as_str().unwrap_or_default(), title),
        gist,
        input: if input.as_object().is_some_and(|o| !o.is_empty()) {
            input_text(input)
        } else {
            String::new()
        },
        output,
    }
}

/// What a tool call of ACP kind `kind` is called; its `title` for one of
/// no kind it names.
pub(super) fn tool_name(kind: &str, title: &str) -> String {
    let name = match kind {
        "read" => "Read",
        "edit" => "Edit",
        "delete" => "Delete",
        "move" => "Move",
        "search" => "Search",
        "execute" => "Shell",
        "think" => "Think",
        "fetch" => "Fetch",
        _ => title.split_whitespace().next().unwrap_or("Tool"),
    };
    name.trim_matches('`').to_owned()
}

/// A file's text as a change has it. Cursor gives a new file's old text as
/// `-- /dev/null` and its new text after a `++ b/<path>` line.
fn file_text(text: &str) -> &str {
    if text.starts_with("-- /dev/null") {
        return "";
    }
    match text.strip_prefix("++ ") {
        Some(rest) => rest.split_once('\n').map_or("", |(_, body)| body),
        None => text,
    }
}

/// The lines of `old` and `new` that differ: Cursor gives a file's whole
/// text before and after, and the lines both start and end with are no
/// change.
fn changed_lines(old: &str, new: &str) -> (String, String) {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = (old.iter().zip(&new)).take_while(|(a, b)| a == b).count();
    let tail = (old[head..].iter().rev())
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let part = |lines: &[&str]| lines[head..lines.len() - tail].join("\n");
    (part(&old), part(&new))
}

/// A plan's entries as a markdown list of tasks.
fn plan_md(entries: &[Value]) -> String {
    (entries.iter())
        .map(|e| {
            let done = if e["status"].as_str() == Some("completed") {
                "x"
            } else {
                " "
            };
            format!("- [{done}] {}", e["content"].as_str().unwrap_or_default())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(lines: &[Value]) -> Vec<Item> {
        let (mut b, mut parser) = (Builder::default(), AcpLog::default());
        for line in lines {
            parser.line(&mut b, line);
            b.lines += 1;
        }
        b.items
    }

    #[test]
    fn an_answer_grows_in_its_place_and_a_tool_shows_as_it_is_now() {
        let items = read(&[
            json!({"at": 1, "session": "s1", "cwd": "/w", "agent": "cursor-acp"}),
            json!({"at": 2, "id": "u1", "user": "make b.txt"}),
            json!({"at": 3, "id": "a1", "say": "I'll "}),
            json!({"at": 4, "id": "t1", "tool": {"title": "`ls -la`", "kind": "execute",
                "input": {"command": "ls -la"}, "status": "pending"}}),
            json!({"at": 5, "id": "a1", "say": "make it."}),
            json!({"at": 6, "id": "t1", "tool": {"title": "`ls -la`", "kind": "execute",
                "input": {"command": "ls -la"}, "status": "completed", "out": "a.txt"}}),
            json!({"at": 7, "id": "s1", "stop": "end_turn"}),
        ]);
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[0], Item::User { text, .. } if text == "make b.txt"));
        let Item::Assistant { blocks, .. } = &items[1] else {
            panic!("{:?}", items[1])
        };
        assert_eq!(*blocks, Arc::new(markdown::blocks("I'll make it.")));
        let Item::Tool {
            name, gist, output, ..
        } = &items[2]
        else {
            panic!("{:?}", items[2])
        };
        assert_eq!((name.as_str(), gist.as_str()), ("Shell", "ls -la"));
        assert_eq!(
            output.as_ref().map(|o| (o.text.as_str(), o.failed)),
            Some(("a.txt", false))
        );
    }

    #[test]
    fn a_new_file_cursor_wrote_is_an_edit_of_its_lines() {
        let items = read(&[
            json!({"at": 1, "id": "t1", "tool": {"title": "Edit", "kind": "edit",
            "status": "completed", "diff": [{"path": "/w/b.txt", "old": "-- /dev/null",
            "new": "++ b//w/b.txt\nbye"}]}}),
        ]);
        let Item::Edit { path, diff, .. } = &items[0] else {
            panic!("{:?}", items[0])
        };
        assert_eq!(path, "/w/b.txt");
        assert_eq!(*diff, change("", "bye"));
    }

    #[test]
    fn a_tool_line_holds_what_changed_and_cursors_plan_is_a_plan() {
        let items = read(&[
            json!({"at": 1, "id": "t1", "tool": {"title": "`ls`", "kind": "execute",
                "input": {"command": "ls"}, "status": "pending"}}),
            json!({"at": 2, "id": "t1", "tool": {"status": "completed", "out": "a.txt"}}),
            json!({"at": 3, "id": "t2", "tool": {"title": "Create Plan: X", "kind": "other",
                "input": {"_toolName": "createPlan", "name": "X", "plan": "# X\n\nDo it."}}}),
        ]);
        let Item::Tool { gist, output, .. } = &items[0] else {
            panic!("{:?}", items[0])
        };
        assert_eq!(gist, "ls");
        assert_eq!(output.as_ref().map(|o| o.text.as_str()), Some("a.txt"));
        assert!(matches!(&items[1], Item::Plan { text, .. } if text == "# X\n\nDo it."));
    }

    #[test]
    fn an_edit_of_a_whole_file_shows_the_lines_that_changed() {
        let items = read(&[json!({"at": 1, "id": "t1", "tool": {"kind": "edit",
            "status": "completed", "diff": [{"path": "/w/a.py",
            "old": "a\nb\nc\nd", "new": "a\nB\nc\nd"}]}})]);
        let Item::Edit { diff, .. } = &items[0] else {
            panic!("{:?}", items[0])
        };
        assert_eq!(*diff, change("b", "B"));
    }

    #[test]
    fn a_plan_is_its_tasks_and_a_cancelled_turn_says_so() {
        let items = read(&[
            json!({"at": 1, "id": "p1", "plan": [{"content": "Read", "status": "completed"},
                {"content": "Write", "status": "pending"}]}),
            json!({"at": 2, "id": "x1", "stop": "cancelled"}),
            json!({"at": 3, "model": "composer-2.5"}),
        ]);
        let Item::Plan { text, .. } = &items[0] else {
            panic!("{:?}", items[0])
        };
        assert_eq!(text, "- [x] Read\n- [ ] Write");
        assert!(matches!(&items[1], Item::Note { text, .. } if text == INTERRUPTED));
    }
}
