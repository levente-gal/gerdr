//! Grok's hooks, for live word (see `chat::live`): `gerdr grok-hook` in
//! `~/.grok/hooks/gerdr.json`. Grok gives a hook Claude's names beside its
//! own and runs it in the pane's environment (its daemon is the TUI's own
//! process), so Claude's reading of an event serves; its chat is named by
//! id. It runs Claude's hooks too, which leave it to this one.

use std::path::Path;

use serde_json::Value;

use crate::{
    agents::integrations::{
        claude::live::what_of as claudes,
        common::{
            hook,
            install::{self, Changed, hook_command},
        },
    },
    chat::live::{self, What},
};

/// The subcommand Grok's hooks run.
pub(super) const HOOK_COMMAND: &str = "grok-hook";
/// The agent, as herdr names it.
const AGENT: &str = "grok";
/// The hook events gerdr listens to, each with how long its hook may take,
/// in seconds. Grok has no `PermissionRequest`: its approvals stay on its
/// screen.
const EVENTS: [(&str, u64); 7] = [
    ("SessionStart", 5),
    ("PreToolUse", 5),
    ("PostToolUse", 5),
    ("PostToolUseFailure", 5),
    ("Stop", 5),
    ("StopFailure", 5),
    ("StopCancelled", 5),
];

/// `gerdr grok-hook`: read the hook's input from stdin and tell gerdr.
/// Always exits at once without gerdr, and never fails the hook.
pub(super) fn run_hook() {
    let Some(payload) = hook::pane_input() else {
        return;
    };
    if let Some(what) = what_of(&payload) {
        hook::tell(AGENT, live::now_ms(), what);
    }
}

/// What hook input `payload` says; `None` for what gerdr doesn't hear.
fn what_of(payload: &Value) -> Option<What> {
    match payload.get("hook_event_name")?.as_str()? {
        "SessionStart" => Some(What::Session {
            kind: "id".into(),
            value: payload["session_id"].as_str()?.to_owned(),
        }),
        "StopFailure" | "StopCancelled" => Some(What::TurnEnd),
        // A command that fails comes as PostToolUse with its exit code
        // (2.0.13): PostToolUseFailure didn't come for one, nor for a
        // file not found.
        "PostToolUse" => match claudes(payload, "")? {
            What::ToolEnd { call, failed } => Some(What::ToolEnd {
                call,
                failed: failed || payload["tool_response"]["exit_code"].as_i64().unwrap_or(0) != 0,
            }),
            what => Some(what),
        },
        "PreToolUse" | "PostToolUseFailure" | "Stop" => claudes(payload, ""),
        _ => None,
    }
}

/// Add gerdr's hooks to Grok under home folder `home`, if it is installed:
/// a file of gerdr's own among its hooks.
pub(super) fn install(home: &Path) -> Vec<Result<Option<Changed>, String>> {
    if !home.join(".grok").is_dir() {
        return Vec::new();
    }
    vec![hook_command(HOOK_COMMAND).and_then(|command| {
        install::install(&home.join(".grok/hooks/gerdr.json"), |text| {
            install::with_hooks(text, &command, HOOK_COMMAND, &EVENTS)
        })
    })]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Grok 2.0.7's input to a hook, cut to what gerdr reads; 2.0.13's is
    /// the same but for a command's result.
    fn event(name: &str, more: Value) -> Value {
        let mut payload = json!({
            "hookEventName": "session_start",
            "hook_event_name": name,
            "session_id": "c9e007be-7a6f-4486-8c61-f6dd2a866cb7",
            "tool_name": "run_terminal_command",
            "tool_input": { "command": "ls", "description": "List files in workspace" },
            "tool_use_id": "call-fbbae581-0\nfc_df28396b_0",
        });
        for (key, value) in more.as_object().unwrap() {
            payload[key] = value.clone();
        }
        payload
    }

    #[test]
    fn hooks_say_what_grok_does() {
        let what = |name: &str| what_of(&event(name, json!({})));
        assert_eq!(
            what("SessionStart"),
            Some(What::Session {
                kind: "id".into(),
                value: "c9e007be-7a6f-4486-8c61-f6dd2a866cb7".into()
            })
        );
        let call = "call-fbbae581-0\nfc_df28396b_0".to_owned();
        assert!(matches!(what("PreToolUse"), Some(What::ToolStart { call: c, .. }) if c == call));
        // Its tool's result is a text, not Claude's object.
        let done = what_of(&event(
            "PostToolUse",
            json!({ "tool_response": "{\"exit_code\": 0}" }),
        ));
        assert_eq!(
            done,
            Some(What::ToolEnd {
                call: call.clone(),
                failed: false
            })
        );
        // 2.0.13 gives a command's result as an object, its exit code in it.
        let failed = what_of(&event(
            "PostToolUse",
            json!({ "tool_response": { "type": "Bash", "exit_code": 1 } }),
        ));
        assert_eq!(
            failed,
            Some(What::ToolEnd {
                call: call.clone(),
                failed: true
            })
        );
        let passed = what_of(&event(
            "PostToolUse",
            json!({ "tool_response": { "type": "Bash", "exit_code": 0 } }),
        ));
        assert!(matches!(passed, Some(What::ToolEnd { failed: false, .. })));
        assert_eq!(
            what("PostToolUseFailure"),
            Some(What::ToolEnd { call, failed: true })
        );
        for end in ["Stop", "StopFailure", "StopCancelled"] {
            assert_eq!(what(end), Some(What::TurnEnd), "{end}");
        }
        assert_eq!(what("UserPromptSubmit"), None);
        assert_eq!(what("PermissionRequest"), None);
    }

    #[test]
    fn its_hooks_file_runs_gerdr_on_each_event() {
        let text =
            install::with_hooks(None, "'/x/gerdr' grok-hook", HOOK_COMMAND, &EVENTS).unwrap();
        let file: Value = serde_json::from_str(&text).unwrap();
        for (event, _) in EVENTS {
            let command = &file["hooks"][event][0]["hooks"][0]["command"];
            assert_eq!(command, "'/x/gerdr' grok-hook", "{event}");
        }
    }
}
