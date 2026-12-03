//! Agents gerdr drives over the Agent Client Protocol (ACP), through its
//! host in their pane (`host`; see docs/adr/0002). The host writes what
//! happens to a log of gerdr's own, one JSON object a line, which is the
//! chat's transcript (`parse`). Every line has `at` (ms since the epoch)
//! and, but the first, an `id`: the item it makes or adds to.
//!
//! | Line | What |
//! |---|---|
//! | `session`, `cwd`, `agent` | the first line: the session and where it runs |
//! | `user` | what the user said |
//! | `say` / `think` | more of an answer, or of its thinking: the text goes on that of the same `id` |
//! | `tool` | what changed of a tool call: `title`, `kind`, `input`, `status`, `out`, `diff` (`path`, `old`, `new`); the fields not there stay as they were. Cursor's plan is one, `input._toolName` `createPlan` |
//! | `plan` | the plan as it is now: entries of `content` and `status` |
//! | `stop` | the turn ended, and why (`end_turn`, `cancelled`, …) |
//! | `note` | what the host says in the chat (an error) |
//! | `model`, `mode` | the session switched to it |

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub mod host;
pub(crate) mod parse;

/// The folder of agent `command`'s logs, under `acp` (`Homes::acp`).
pub fn log_dir(acp: &Path, command: &str) -> PathBuf {
    acp.join(command)
}

/// The log of session `id` in `dir`.
pub fn log_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.jsonl"))
}

/// Where the host keeps the models its agent last offered, in `dir`:
/// `Integration::list_models` reads them from there.
pub fn models_path(dir: &Path) -> PathBuf {
    dir.join("models.json")
}

/// Where the host keeps the slash commands its agent offers, by folder,
/// in `dir`: a JSON object of folder to `[name, about]` pairs.
pub fn commands_path(dir: &Path) -> PathBuf {
    dir.join("commands.json")
}

/// The commands as kept in `dir`, by folder; empty when none were.
pub fn kept_commands(dir: &Path) -> BTreeMap<String, Vec<(String, String)>> {
    (std::fs::read_to_string(commands_path(dir)).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The commands the host's agent last offered in folder `cwd`, as `dir`
/// keeps them: none before a session there said them.
pub fn commands(dir: &Path, cwd: &Path) -> Option<Vec<(String, String)>> {
    kept_commands(dir).remove(cwd.to_string_lossy().as_ref())
}

/// How the host's status row begins: `── ACP · <mode> · <model> · <state>`.
pub const STATUS: &str = "── ACP · ";

/// How the host's status row says, as its part 3, whether the agent
/// approves every tool itself: `auto-approve on`, `off` or `unknown`; not
/// there for an agent that can't.
pub const AUTO: &str = "auto-approve ";

/// Part `n` of the host's status row among a screen's `rows` (last ones not
/// empty, trimmed, last first): 0 its mode, 1 its model.
pub fn shown<'a>(rows: &[&'a str], n: usize) -> Option<&'a str> {
    let row = rows.iter().find_map(|row| row.strip_prefix(STATUS))?;
    row.split(" · ")
        .nth(n)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// The models the host last kept in `dir`, as offers: none before its
/// first session, which starts on the agent's own choice.
pub fn models(dir: &Path) -> Result<Vec<crate::features::stages::models::Offer>, String> {
    let Ok(text) = std::fs::read_to_string(models_path(dir)) else {
        return Ok(Vec::new());
    };
    let listed: Vec<(String, String)> =
        serde_json::from_str(&text).map_err(|err| format!("its models file: {err}"))?;
    Ok(listed
        .into_iter()
        .map(|(id, name)| crate::features::stages::models::Offer { id, name })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_kept_by_folder() {
        let dir = std::env::temp_dir().join(format!("gerdr-acp-commands-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(commands(&dir, Path::new("/w")), None);
        let kept = BTreeMap::from([(
            "/w".to_owned(),
            vec![("review".to_owned(), "Review it".to_owned())],
        )]);
        std::fs::write(commands_path(&dir), serde_json::to_string(&kept).unwrap()).unwrap();
        assert_eq!(
            commands(&dir, Path::new("/w")),
            Some(vec![("review".to_owned(), "Review it".to_owned())])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_status_row_says_the_mode_and_the_model() {
        let rows = ["› ", "── ACP · Plan · composer-2.5 · idle", "done"];
        assert_eq!(shown(&rows, 0), Some("Plan"));
        assert_eq!(shown(&rows, 1), Some("composer-2.5"));
        assert_eq!(shown(&["some text"], 0), None);
        let rows = ["── ACP · Agent · grok-4.7 · idle · auto-approve on"];
        assert_eq!(shown(&rows, 3), Some("auto-approve on"));
    }
}
