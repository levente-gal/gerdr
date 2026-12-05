//! A title for a Claude Code pane that has none. Claude Code titles its
//! terminal with a name it makes from the first prompt; when that fails,
//! the title stays "Claude Code" for good, and every such pane looks the
//! same. Its first prompt, read from its transcript, stands in.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read},
    path::Path,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::find::by_id;
use crate::{ai_work::locate::Homes, panes::herdr::AgentInfo};

/// What Claude Code's terminal title says when it has no title of its own.
const BARE: &str = "Claude Code";
/// How far into a transcript its first prompt is looked for.
const READ_AT_MOST: u64 = 2 << 20;
/// The longest title kept, in chars: the row shows less.
const LONGEST: usize = 200;
/// How long a pane whose transcript has no prompt yet waits to be read again.
const RETRY: Duration = Duration::from_secs(15);
/// Commands that tell nothing of what a chat is about.
const BOOKKEEPING: &[&str] = &[
    "clear",
    "compact",
    "effort",
    "model",
    "fast",
    "config",
    "rename",
    "resume",
    "context",
    "cost",
    "status",
    "help",
    "permissions",
    "memory",
    "mcp",
    "login",
    "logout",
    "theme",
    "agents",
    "hooks",
    "plugin",
    "doctor",
    "usage",
    "statusline",
    "output-style",
];

/// First prompts already read, by Claude Code session id.
#[derive(Default)]
pub(crate) struct Titles {
    read: HashMap<String, (Option<String>, Instant)>,
}

impl Titles {
    /// Give each Claude Code agent in `agents` whose terminal has no title
    /// of its own the first prompt of its chat as its title.
    pub(crate) fn fill(&mut self, agents: &mut [AgentInfo]) {
        let mut homes = None;
        for agent in agents.iter_mut().filter(|a| untitled(a)) {
            let Some(id) = (agent.agent_session.as_ref())
                .filter(|s| s.agent == "claude" && s.kind == "id")
                .map(|s| s.value.clone())
            else {
                continue;
            };
            // It goes into a path: an id, not a way out of the folder.
            if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                continue;
            }
            let now = Instant::now();
            let fresh = |(title, at): &(Option<String>, Instant)| {
                title.is_some() || now.duration_since(*at) < RETRY
            };
            if !self.read.get(&id).is_some_and(fresh) {
                let homes = homes.get_or_insert_with(Homes::here);
                let title = (homes.as_ref())
                    .and_then(|homes| by_id(homes, &id))
                    .and_then(|found| first_prompt(&found.main));
                self.read.insert(id.clone(), (title, now));
            }
            agent.title = self.read[&id].0.clone();
        }
    }
}

/// Whether `agent` is Claude Code with no title but its own name.
fn untitled(agent: &AgentInfo) -> bool {
    let term = (agent.terminal_title_stripped.as_deref()).or(agent.terminal_title.as_deref());
    agent.agent.as_deref() == Some("claude")
        && agent.title.is_none()
        && term.is_none_or(|t| t.trim() == BARE)
}

/// The first prompt the user gave in the transcript at `path`, on one line.
fn first_prompt(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path)
        .inspect_err(|err| tracing::debug!("claude title: {}: {err}", path.display()))
        .ok()?;
    BufReader::new(file.take(READ_AT_MOST))
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .find_map(|line| prompt_of(&line))
}

/// What `line` asked, if it is a prompt the user gave.
fn prompt_of(line: &Value) -> Option<String> {
    let skip = |flag: &str| line[flag] == true;
    if line["type"] != "user" || skip("isMeta") || skip("isSidechain") || skip("isCompactSummary") {
        return None;
    }
    let content = &line["message"]["content"];
    let text = match content.as_str() {
        Some(text) => text.to_owned(),
        None => (content.as_array()?.iter())
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    };
    let text = text.trim();
    let said = if let Some(name) = between(text, "<command-name>", "</command-name>") {
        let name = name.trim_start_matches('/');
        if BOOKKEEPING.contains(&name) {
            return None;
        }
        let args = between(text, "<command-args>", "</command-args>").unwrap_or_default();
        format!("/{name} {args}")
    } else if let Some(pasted) = text.strip_prefix("<pasted_content") {
        let pasted = pasted.split_once('>')?.1;
        pasted
            .split("</pasted_content")
            .next()
            .unwrap_or(pasted)
            .to_owned()
    } else if text.starts_with('<') {
        // Notes Claude Code or other sessions put in: command output,
        // task and agent messages.
        return None;
    } else {
        text.to_owned()
    };
    let words = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let one_line: String = words.chars().take(LONGEST).collect();
    (!one_line.is_empty()).then_some(one_line)
}

/// The text in `text` between `open` and `close`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(open)?;
    Some(rest.split_once(close)?.0.trim())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn user(content: Value) -> Value {
        json!({ "type": "user", "message": { "role": "user", "content": content } })
    }

    #[test]
    fn a_typed_prompt_is_the_title() {
        let line = user(json!("my #771 feature is stacked,\n  what now?"));
        assert_eq!(
            prompt_of(&line).as_deref(),
            Some("my #771 feature is stacked, what now?")
        );
    }

    #[test]
    fn bookkeeping_and_notes_are_not_prompts() {
        let clear = "<command-name>/clear</command-name>\n<command-message>clear</command-message>\n<command-args></command-args>";
        assert_eq!(prompt_of(&user(json!(clear))), None);
        let caveat = "<local-command-caveat>The command below was run</local-command-caveat>";
        assert_eq!(prompt_of(&user(json!(caveat))), None);
        let task = "<task-notification> <task-id>b78</task-id>";
        assert_eq!(prompt_of(&user(json!(task))), None);
        let mut meta = user(json!("Base directory for this skill"));
        meta["isMeta"] = true.into();
        assert_eq!(prompt_of(&meta), None);
        let result = user(json!([{ "type": "tool_result", "content": "ok" }]));
        assert_eq!(prompt_of(&result), None);
    }

    #[test]
    fn a_skill_command_and_a_paste_say_what_they_are() {
        let skill = "<command-message>improve-codebase-architecture</command-message>\n<command-name>/improve-codebase-architecture</command-name>\n<command-args>src/chat</command-args>";
        assert_eq!(
            prompt_of(&user(json!(skill))).as_deref(),
            Some("/improve-codebase-architecture src/chat")
        );
        let paste = r#"<pasted_content id="8406"> the retro on the ship page needs work </pasted_content id="8406">"#;
        assert_eq!(
            prompt_of(&user(json!([{ "type": "text", "text": paste }]))).as_deref(),
            Some("the retro on the ship page needs work")
        );
    }

    #[test]
    fn only_a_bare_claude_title_is_filled() {
        let agent = |kind: &str, term: &str| {
            let mut info: AgentInfo = serde_json::from_value(json!({
                "pane_id": "w1:p1", "terminal_id": "t", "workspace_id": "w1", "tab_id": "w1:t1",
                "agent": kind, "terminal_title_stripped": term,
            }))
            .unwrap();
            info.terminal_title = Some(format!("◑ {term}"));
            info
        };
        assert!(untitled(&agent("claude", "Claude Code")));
        assert!(!untitled(&agent("claude", "Claude agent titles in herdr")));
        assert!(!untitled(&agent("grok", "Claude Code")));
    }

    #[test]
    fn the_first_prompt_is_read_past_the_bookkeeping() {
        let dir = std::env::temp_dir().join(format!("gerdr-claude-title-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.jsonl");
        let lines = [
            json!({ "type": "mode", "mode": "auto" }),
            user(json!("<command-name>/clear</command-name>")),
            user(json!("fix the sidebar titles")),
            user(json!("yes to all")),
        ];
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        std::fs::write(&path, text.join("\n")).unwrap();
        assert_eq!(
            first_prompt(&path).as_deref(),
            Some("fix the sidebar titles")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
