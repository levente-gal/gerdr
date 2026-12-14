//! Codex's hooks, for live word (see `chat::live`): `gerdr codex-hook` reads
//! a hook's input and tells gerdr. Codex reads hooks in Claude Code's form
//! from `~/.codex/hooks.json`, and runs one only once it is trusted, by its
//! hash under `[hooks.state]` in `~/.codex/config.toml`: gerdr trusts the
//! hooks it adds, so Codex doesn't ask at each start.

use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    agents::integrations::common::{
        hook,
        install::{self, Changed, hook_command, with_hooks},
    },
    ai_work::panel::tool_gist,
    chat::live::{self, ASK_WAIT, Answer, AskReply, What},
};

/// The subcommand Codex's hooks run.
pub const HOOK_COMMAND: &str = "codex-hook";
/// The agent, as herdr names it.
const AGENT: &str = "codex";
/// The hook events gerdr listens to, each with its key in Codex's trust
/// table and how long its hook may take, in seconds: an ask waits for the
/// chat's answer.
const EVENTS: [(&str, &str, u64); 5] = [
    ("SessionStart", "session_start", 5),
    ("PreToolUse", "pre_tool_use", 5),
    ("PostToolUse", "post_tool_use", 5),
    ("Stop", "stop", 5),
    (
        "PermissionRequest",
        "permission_request",
        ASK_WAIT.as_secs() + 30,
    ),
];
/// The most of a tool's input an ask shows, in chars.
const MAX_ASK_INPUT: usize = 4000;

/// `gerdr codex-hook`: read the hook's input from stdin and tell gerdr; for
/// `PermissionRequest`, print the chat's answer, if any. Always exits at
/// once without gerdr, and never fails the hook.
pub fn run_hook() {
    let Some(payload) = hook::pane_input() else {
        return;
    };
    let now = live::now_ms();
    let ask = format!("codex-{}-{now}", std::process::id());
    let Some(what) = what_of(&payload, &ask) else {
        return;
    };
    if let Some(out) = hook::tell(AGENT, now, what).and_then(decision) {
        println!("{out}");
    }
}

/// Add gerdr's hooks to Codex under home folder `home`, if it is installed,
/// and trust them.
pub fn install(home: &Path) -> Vec<Result<Option<Changed>, String>> {
    let dir = home.join(".codex");
    if !dir.is_dir() {
        return Vec::new();
    }
    let command = match hook_command(HOOK_COMMAND) {
        Ok(command) => command,
        Err(err) => return vec![Err(err)],
    };
    let hooks_path = dir.join("hooks.json");
    let events = EVENTS.map(|(event, _, timeout)| (event, timeout));
    let hooks = install::install(&hooks_path, |text| {
        with_hooks(text, &command, HOOK_COMMAND, &events)
    });
    let trust = std::fs::read_to_string(&hooks_path)
        .map_err(|err| format!("{}: {err}", hooks_path.display()))
        // Codex 0.171 keyed its trust by the file's real path, links
        // followed; its app server (0.172 on) by the path through `home`
        // (probed): trust both.
        .and_then(|text| {
            let mut all = trusts(&hooks_path, &text, &command)?;
            if let Ok(real) = crate::sys::fs::canonical(&hooks_path)
                && real != hooks_path
            {
                all.extend(trusts(&real, &text, &command)?);
            }
            Ok(all)
        });
    let config = trust.and_then(|trusts| {
        install::install(&dir.join("config.toml"), |text| trusted(text, &trusts))
    });
    vec![hooks, config]
}

/// What hook input `payload` says, an ask named `ask`; `None` for what
/// gerdr doesn't hear. A subagent's tools (its `agent_id`) are its card's,
/// not the chat's.
fn what_of(payload: &Value, ask: &str) -> Option<What> {
    let text = |key: &str| payload.get(key).and_then(Value::as_str).map(str::to_owned);
    let input = &payload["tool_input"];
    let main = payload.get("agent_id").is_none();
    Some(match payload.get("hook_event_name")?.as_str()? {
        "SessionStart" => What::Session {
            kind: "id".into(),
            value: text("session_id")?,
        },
        "PreToolUse" if main => What::ToolStart {
            call: text("tool_use_id")?,
            name: text("tool_name")?,
            gist: tool_gist(input).unwrap_or_default(),
        },
        // shortcut: Codex's tool_response says nothing of failing, so no
        // call ends failed here; the rollout still shows it.
        "PostToolUse" if main => What::ToolEnd {
            call: text("tool_use_id")?,
            failed: false,
        },
        "Stop" => What::TurnEnd,
        "PermissionRequest" => {
            let mut shown = serde_json::to_string_pretty(input).unwrap_or_default();
            if let Some((cut, _)) = shown.char_indices().nth(MAX_ASK_INPUT) {
                shown.truncate(cut);
                shown.push('…');
            }
            What::Ask {
                ask: ask.to_owned(),
                plan: false,
                tool: text("tool_name")?,
                gist: tool_gist(input).unwrap_or_default(),
                input: shown,
                questions: Vec::new(),
                choices: Vec::new(),
                // Codex 0.171 shows "Running hook" while the hook waits, and
                // its own prompt only once the hook ends (probed).
                tui_prompts: false,
            }
        }
        _ => return None,
    })
}

/// What the hook prints for the chat's `answer`: nothing for `Pass`, so
/// Codex asks as it always does. Codex takes no new input from an allow.
fn decision(answer: Answer) -> Option<String> {
    let decision = match answer.reply {
        AskReply::Allow => json!({ "behavior": "allow" }),
        AskReply::Deny => json!({
            "behavior": "deny",
            "message": answer.message.unwrap_or_else(|| "Denied from gerdr's chat".into()),
        }),
        // It asks with no choices: none can be picked.
        AskReply::Pass | AskReply::Choice(_) => return None,
    };
    let out = json!({
        "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision }
    });
    Some(out.to_string())
}

/// The trust Codex keeps for gerdr's hooks running `command` in
/// `hooks_text`, the text of `hooks_path`: each hook's key and hash, as
/// Codex 0.171 makes them (`hooks/src/engine/discovery.rs`: the key is
/// `<file>:<event>:<group>:<hook>`, the hash a SHA-256 of the hook's JSON,
/// keys sorted).
fn trusts(
    hooks_path: &Path,
    hooks_text: &str,
    command: &str,
) -> Result<Vec<(String, String)>, String> {
    let root: Value = serde_json::from_str(hooks_text).map_err(|err| err.to_string())?;
    let mut found = Vec::new();
    for (event, key, _) in EVENTS {
        let groups = root["hooks"][event].as_array().into_iter().flatten();
        for (g, group) in groups.enumerate() {
            let hooks = group["hooks"].as_array().into_iter().flatten();
            for (h, hook) in hooks.enumerate() {
                if hook["command"].as_str() != Some(command) {
                    continue;
                }
                // Codex hears no matcher on Stop.
                let matcher = group["matcher"].as_str().filter(|_| event != "Stop");
                let hash = hook_hash(
                    key,
                    matcher,
                    command,
                    hook["timeout"].as_u64().unwrap_or(600),
                );
                found.push((format!("{}:{key}:{g}:{h}", hooks_path.display()), hash));
            }
        }
    }
    Ok(found)
}

/// Codex's hash of a command hook of event `key`.
fn hook_hash(key: &str, matcher: Option<&str>, command: &str, timeout: u64) -> String {
    let hook = json!({ "type": "command", "command": command, "timeout": timeout, "async": false });
    let mut identity = json!({ "event_name": key, "hooks": [hook] });
    if let Some(matcher) = matcher {
        identity["matcher"] = matcher.into();
    }
    // serde_json's objects keep their keys sorted, as Codex hashes them.
    let digest = Sha256::digest(identity.to_string());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

/// `existing`, the text of `~/.codex/config.toml`, with each of `trusts`
/// (a hook's key and hash) trusted, all else kept as it was.
fn trusted(existing: Option<&str>, trusts: &[(String, String)]) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = (existing.unwrap_or_default())
        .parse()
        .map_err(|err: toml_edit::TomlError| err.to_string())?;
    let table = |parent: &mut toml_edit::Table, key: &str| -> Result<(), String> {
        if !parent.contains_key(key) {
            let mut new = toml_edit::Table::new();
            new.set_implicit(true);
            parent.insert(key, toml_edit::Item::Table(new));
        }
        parent[key]
            .is_table()
            .then_some(())
            .ok_or_else(|| format!("\"{key}\" isn't a table"))
    };
    table(doc.as_table_mut(), "hooks")?;
    let hooks = doc["hooks"]
        .as_table_mut()
        .ok_or("\"hooks\" isn't a table")?;
    table(hooks, "state")?;
    let state = hooks["state"]
        .as_table_mut()
        .ok_or("\"state\" isn't a table")?;
    for (key, hash) in trusts {
        if state.get(key).and_then(|s| s.get("trusted_hash")?.as_str()) == Some(hash) {
            continue;
        }
        table(state, key)?;
        state[key.as_str()]["trusted_hash"] = toml_edit::value(hash);
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let text = match name {
            "SessionStart" => include_str!("fixtures/hook-SessionStart.json"),
            "PreToolUse" => include_str!("fixtures/hook-PreToolUse.json"),
            "PostToolUse" => include_str!("fixtures/hook-PostToolUse.json"),
            "PermissionRequest" => include_str!("fixtures/hook-PermissionRequest.json"),
            "Stop" => include_str!("fixtures/hook-Stop.json"),
            _ => unreachable!(),
        };
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn hooks_say_what_codex_does() {
        let what = |name| what_of(&fixture(name), "q1");
        let call = "exec-34390587-8b0f-42ec-88b5-5987b80b72e0";
        assert_eq!(
            what("SessionStart"),
            Some(What::Session {
                kind: "id".into(),
                value: "01a21e72-3835-7820-88e3-0bab9efd3aa8".into(),
            })
        );
        assert_eq!(
            what("PreToolUse"),
            Some(What::ToolStart {
                call: call.into(),
                name: "Bash".into(),
                gist: "echo hi > out.txt".into(),
            })
        );
        let end = What::ToolEnd {
            call: call.into(),
            failed: false,
        };
        assert_eq!(what("PostToolUse"), Some(end));
        assert_eq!(what("Stop"), Some(What::TurnEnd));
        let Some(What::Ask {
            ask,
            tool,
            gist,
            input,
            plan,
            ..
        }) = what("PermissionRequest")
        else {
            panic!("not an ask");
        };
        assert_eq!((ask.as_str(), tool.as_str(), plan), ("q1", "Bash", false));
        assert_eq!(gist, "echo hi > out.txt");
        assert!(
            input.contains("\"command\": \"echo hi > out.txt\""),
            "{input}"
        );
        // A subagent's tool is its card's.
        let mut sub = fixture("PreToolUse");
        sub["agent_id"] = "a1".into();
        assert_eq!(what_of(&sub, "q1"), None);
    }

    #[test]
    fn the_chats_answer_is_codexs_decision() {
        let reply = |reply| Answer {
            ask: "q1".into(),
            reply,
            answers: None,
            message: None,
        };
        let out: Value = serde_json::from_str(&decision(reply(AskReply::Allow)).unwrap()).unwrap();
        let allow = json!({"hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": {"behavior": "allow"}
        }});
        assert_eq!(out, allow);
        let out = decision(reply(AskReply::Deny)).unwrap();
        assert!(out.contains(r#""behavior":"deny""#), "{out}");
        assert!(out.contains("Denied from gerdr's chat"), "{out}");
        assert_eq!(decision(reply(AskReply::Pass)), None);
    }

    #[test]
    fn hashes_are_codexs() {
        // Hashes Codex 0.171 ran these hooks by, and no others.
        let command = "/home/lgal/.cache/gapprobe-codex/dump.sh";
        assert_eq!(
            hook_hash("pre_tool_use", Some("*"), command, 5),
            "sha256:c8003e6dc54ab9a352ebfd8dff74f13b81c381bdea5e8540224ac594ef5ce782"
        );
        assert_eq!(
            hook_hash("stop", None, command, 5),
            "sha256:63576bd85cbbfed00d05c674826471cecc67735c651e69e5ea23e2616247e815"
        );
    }

    #[test]
    fn gerdrs_hooks_go_in_trusted() {
        let command = "/opt/gerdr codex-hook";
        let events = EVENTS.map(|(event, _, timeout)| (event, timeout));
        let theirs = r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "notify-send done"}]}]}}"#;
        let hooks = with_hooks(Some(theirs), command, HOOK_COMMAND, &events).unwrap();
        let path = Path::new("/home/u/.codex/hooks.json");
        let trusts = trusts(path, &hooks, command).unwrap();
        let keys: Vec<&str> = trusts.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "/home/u/.codex/hooks.json:session_start:0:0",
                "/home/u/.codex/hooks.json:pre_tool_use:0:0",
                "/home/u/.codex/hooks.json:post_tool_use:0:0",
                // After the user's own Stop hook.
                "/home/u/.codex/hooks.json:stop:1:0",
                "/home/u/.codex/hooks.json:permission_request:0:0",
            ]
        );
        assert_eq!(
            trusts[1].1,
            hook_hash("pre_tool_use", Some("*"), command, 5)
        );
        let config = "model = \"x\"\n\n[hooks.state.\"p:stop:0:0\"]\ntrusted_hash = \"sha256:1\"\n";
        let out = trusted(Some(config), &trusts).unwrap();
        assert!(out.starts_with(config), "{out}");
        let doc: toml::Table = out.parse().unwrap();
        let state = &doc["hooks"]["state"];
        assert_eq!(
            state["/home/u/.codex/hooks.json:stop:1:0"]["trusted_hash"].as_str(),
            Some(trusts[3].1.as_str())
        );
        assert_eq!(trusted(Some(&out), &trusts).unwrap(), out);
        let fresh = trusted(None, &trusts).unwrap();
        assert!(!fresh.contains("[hooks]\n"), "{fresh}");
        assert!(trusted(Some("hooks = 1"), &trusts).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_home_trusts_both_paths() {
        let dir = std::env::temp_dir().join(format!("gerdr-codex-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("real/.codex")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        let done = install(&dir.join("link"));
        assert!(done.iter().all(Result::is_ok), "{done:?}");
        let config = std::fs::read_to_string(dir.join("real/.codex/config.toml")).unwrap();
        let real = crate::sys::fs::canonical(&dir)
            .unwrap()
            .join("real/.codex/hooks.json");
        for hooks in [dir.join("link/.codex/hooks.json"), real] {
            let key = format!("{}:permission_request:0:0", hooks.display());
            assert!(config.contains(&key), "{key} in {config}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
