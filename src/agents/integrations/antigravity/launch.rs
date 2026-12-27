//! Starting the Antigravity CLI: its folders and their trust, the chat it
//! makes first, the model a chat ran on.

use std::path::PathBuf;

use crate::{
    agents::integrations::common::{self, files::lines_back},
    feature::agents::program,
};

/// Command `line` allowed into `dirs`. It asks to trust each new folder it
/// starts in, and has no flag against that: `--settings`, which it never
/// saves, says the folder is trusted (1.6.4; that exact folder, not one
/// above it). The shell that runs `line` is in that folder. A command with
/// `--settings` of its own keeps those, and the question.
pub(super) fn add_dirs(mut line: String, dirs: &[PathBuf]) -> String {
    if !line.contains("--settings") {
        line.push_str(r#" --settings "{\"trustedWorkspaces\":[\"$PWD\"]}""#);
    }
    common::launch::add_dirs(line, dirs)
}

/// Makes an empty chat in the folder it runs in, with program `$2`, and
/// writes its id to file `$1` and out. Only its ACP server makes one
/// without a turn of the model. That stops once its input ends, so the
/// input stays open until the id is there, 15 s at most. An error (signed
/// out) is an empty line, which ends the wait: `--resume ""` then starts a
/// chat of its own, or its sign-in.
const NEW_CHAT: &str = concat!(
    r#"rm -f "$1"; { printf "%s\n" "#,
    r#""{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":1,\"clientCapabilities\":{}}}" "#,
    r#""{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"session/new\",\"params\":{\"cwd\":\"$PWD\",\"mcpServers\":[]}}"; "#,
    r#"n=0; while [ ! -s "$1" ] && [ $n -lt 150 ]; do sleep 0.1; n=$((n+1)); done; } | "#,
    r#""$2" acp | "#,
    r#"sed -n "/\"sessionId\"/{s/.*\"sessionId\":\"\([^\"]*\)\".*/\1/p;q;};/\"error\"/{s/.*//p;q;}" | tee "$1""#,
);

/// What makes it start a chat made first, its id kept in `id_file`
/// (shell-quoted); `base` is its command.
pub(super) fn new_chat(base: &str, id_file: &str) -> String {
    format!(
        " --resume \"$(sh -c '{NEW_CHAT}' sh {id_file} {})\"",
        program(base)
    )
}

/// The model of the last answer in transcript `raw`.
pub(super) fn last_model(raw: &[u8]) -> Option<String> {
    lines_back(raw)
        .filter(|v| v["type"] == "PLANNER_RESPONSE")
        .find_map(|v| Some(v["model"].as_str()?.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `new_chat` gives, with an `agy acp` that answers `answer`, and
    /// what it leaves in the id file.
    fn made(name: &str, answer: &str) -> (String, String) {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::ai_work::write::tests::scratch(name);
        std::fs::create_dir_all(&dir).unwrap();
        // Answers as `agy acp` does, then runs until its input ends.
        let agy = dir.join("agy");
        let script = format!(
            "#!/bin/sh\nread -r a; read -r b\n\
            echo '{{\"id\":1,\"result\":{{}}}}'\n\
            echo '{answer}'\n\
            cat >/dev/null\n"
        );
        std::fs::write(&agy, script).unwrap();
        std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
        let id_file = dir.join("plan 1.session");
        std::fs::write(&id_file, "an older one").unwrap();
        let words = new_chat(
            &agy.to_string_lossy(),
            &crate::panes::desktop::shell_quote(&id_file.to_string_lossy()),
        );
        let out = std::process::Command::new("sh")
            .args(["-c", &format!("printf '%s|' {words}")])
            .output()
            .unwrap();
        let kept = std::fs::read_to_string(&id_file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (String::from_utf8_lossy(&out.stdout).into_owned(), kept)
    }

    #[test]
    fn a_new_chats_id_is_kept_and_told() {
        let answer = r#"{"id":2,"result":{"sessionId":"c-1","models":{}}}"#;
        let (words, kept) = made("agy-new-chat", answer);
        assert_eq!(words, "--resume|c-1|");
        assert_eq!(kept, "c-1\n");
    }

    #[test]
    fn a_chat_it_cant_make_ends_the_wait() {
        let since = std::time::Instant::now();
        let answer = r#"{"id":2,"error":{"code":-32000,"message":"Authentication required"}}"#;
        let (words, kept) = made("agy-no-chat", answer);
        assert_eq!(words, "--resume||");
        assert_eq!(kept, "\n");
        assert!(since.elapsed().as_secs() < 10);
    }

    #[test]
    fn a_chats_model_is_its_last_answers() {
        let raw = b"{\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-helium-low\"}\n\
            {\"type\":\"PLANNER_RESPONSE\",\"model\":\"gemini-4-hydrogen-high\"}\n\
            {\"type\":\"GENERIC\"}\n";
        assert_eq!(last_model(raw).as_deref(), Some("gemini-4-hydrogen-high"));
        assert_eq!(last_model(b"{\"type\":\"USER_INPUT\"}\n"), None);
    }
}
