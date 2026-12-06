//! Finding a Grok chat, `~/.grok/agent-host/sessions/<id>/session.sqlite`:
//! by id, else by folder and time from its `meta.json`; and what it says of
//! itself: its model and effort, how full its context is.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{
    agents::integrations::{
        common::find::{found, subdirs},
        cursor::{find::cursor_pick, stats::cursor_root_context},
    },
    ai_work::{
        AgentKind, Chat,
        context::Context,
        locate::{Form, Found, Homes, Span, plain_id},
    },
};

/// What a Grok chat's folder holds beside its `session.sqlite`.
const EXTRAS: [&str; 2] = ["meta.json", "usage.json"];

/// The folder of Grok's chats under `homes`.
fn sessions(homes: &Homes) -> PathBuf {
    homes.grok.join("agent-host/sessions")
}

/// Grok chat `id`.
pub(super) fn by_id(homes: &Homes, id: &str) -> Option<Found> {
    if !plain_id(id) {
        return None;
    }
    let folder = sessions(homes).join(id);
    let main = folder.join("session.sqlite");
    if !main.is_file() {
        return None;
    }
    let mut chat = found(AgentKind::Grok, id, main, Form::Store);
    chat.extra = (EXTRAS.iter())
        .map(|name| (name.to_string(), folder.join(name)))
        .filter(|(_, path)| path.is_file())
        .collect();
    Some(chat)
}

/// The Grok chat of `chat`'s run, by folder and time: each chat's
/// `meta.json` says the folders it works in and when it began.
pub(super) fn by_time(
    homes: &Homes,
    chat: &Chat,
    claimed: &HashSet<String>,
    span: Span,
) -> Option<Found> {
    let begun = (subdirs(&sessions(homes)).into_iter())
        .filter_map(|dir| {
            let meta: Value =
                serde_json::from_slice(&std::fs::read(dir.join("meta.json")).ok()?).ok()?;
            let paths = meta["workspacePaths"].as_array()?;
            let ours = (paths.iter().filter_map(Value::as_str))
                .any(|path| chat.folders.iter().any(|f| f == Path::new(path)));
            let at = meta["createdAtMs"].as_u64()? / 1000;
            ours.then(|| Some((dir.file_name()?.to_str()?.to_owned(), at)))?
        })
        .collect();
    (cursor_pick(span, claimed, begun).iter()).find_map(|id| by_id(homes, id))
}

/// The value of `key` in chat database `db`'s `ItemTable`, as JSON.
fn item(db: &Path, key: &str) -> Option<Value> {
    let conn = crate::agents::cursor::open_read_only(db).ok()?;
    let text: String = conn
        .query_row(
            "SELECT CAST(value AS TEXT) FROM ItemTable WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .ok()?;
    serde_json::from_str(&text).ok()
}

/// The model and effort the Grok chat in `db` is on: as picked for it
/// (`/model`, `/effort`, the TUI's own start), else as its last turn ran.
pub(super) fn turn_model(db: &Path) -> Option<(String, Option<String>)> {
    picked(db.parent()?).or_else(|| turn_model_of(&item(db, "agentHost:turnModel")?))
}

/// The model and effort picked for the chat in folder `dir`: its
/// `grok-session-model` holds the model, its `grok-session-effort` a model
/// and that model's effort, a line each.
fn picked(dir: &Path) -> Option<(String, Option<String>)> {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let model = read("grok-session-model")?.trim().to_owned();
    if model.is_empty() {
        return None;
    }
    let effort = read("grok-session-effort").and_then(|text| {
        let mut lines = text.lines().map(str::trim);
        (lines.next()? == model)
            .then(|| lines.next())?
            .map(str::to_owned)
    });
    Some((model, effort.filter(|e| !e.is_empty())))
}

/// `turn`'s model, and its effort: a parameter each model names its own way.
fn turn_model_of(turn: &Value) -> Option<(String, Option<String>)> {
    let model = turn["modelId"].as_str().filter(|m| !m.is_empty())?;
    let effort = (turn["parameters"].as_array().into_iter().flatten())
        .find(|p| {
            matches!(
                p["id"].as_str(),
                Some("reasoning_effort" | "effort" | "reasoning")
            )
        })
        .and_then(|p| p["value"].as_str())
        .map(str::to_owned);
    Some((model.to_owned(), effort))
}

/// The context of the Grok chat in `db`, as its latest root blob says it:
/// the root Cursor's chats keep.
pub(super) fn context(db: &Path) -> Option<Context> {
    let manifest = item(db, "agentHost:sessionManifest")?;
    let key = format!("agentKv:blob:{}", manifest["latestRootBlobIdHex"].as_str()?);
    let conn = crate::agents::cursor::open_read_only(db).ok()?;
    let root: Vec<u8> = conn
        .query_row(
            "SELECT value FROM cursorDiskKV WHERE key = ?1",
            [key],
            |r| r.get(0),
        )
        .ok()?;
    cursor_root_context(&root)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ai_work::write::tests::scratch;

    /// A Grok chat `id` under `home` in folder `cwd`, begun at `at` (s),
    /// its turn on `turn`, holding `blobs`.
    fn session(home: &Path, id: &str, cwd: &str, at: u64, turn: Value, blobs: &[Value]) -> PathBuf {
        let dir = home.join(".grok/agent-host/sessions").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let meta = json!({ "sessionId": id, "createdAtMs": at * 1000, "workspacePaths": [cwd] });
        std::fs::write(dir.join("meta.json"), meta.to_string()).unwrap();
        let db = dir.join("session.sqlite");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
             CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
        )
        .unwrap();
        let put = |table: &str, key: &str, value: Vec<u8>| {
            conn.execute(
                &format!("INSERT INTO {table} VALUES (?1, ?2)"),
                rusqlite::params![key, value],
            )
            .unwrap();
        };
        put(
            "ItemTable",
            "agentHost:turnModel",
            turn.to_string().into_bytes(),
        );
        put("cursorDiskKV", "agentKv:blob:root", vec![0x0a, 0x01, 0x00]);
        for (n, blob) in blobs.iter().enumerate() {
            put(
                "cursorDiskKV",
                &format!("agentKv:blob:{n}"),
                blob.to_string().into_bytes(),
            );
        }
        db
    }

    #[test]
    fn a_grok_chat_is_found_by_id_and_by_folder_and_time() {
        let home = scratch("grok-find");
        let homes = Homes::under(&home);
        let turn = json!({ "modelId": "grok-4.7", "parameters": [
            { "id": "context", "value": "256k" },
            { "id": "reasoning_effort", "value": "high" },
        ]});
        let db = session(&home, "g-1", "/w/a", 1000, turn, &[]);
        session(&home, "g-2", "/w/b", 1000, json!({}), &[]);
        let found = by_id(&homes, "g-1").unwrap();
        assert_eq!(
            (found.agent, found.main.as_path()),
            (AgentKind::Grok, db.as_path())
        );
        assert_eq!(found.extra.len(), 1, "its meta.json");
        assert!(by_id(&homes, "../g-1").is_none() && by_id(&homes, "none").is_none());
        let chat = Chat {
            agent: AgentKind::Grok,
            id: None,
            stage: crate::feature::Stage::Build,
            n: 1,
            started: 1010,
            folders: vec!["/w/a".into()],
            machine: None,
        };
        let none = HashSet::new();
        let by_folder = by_time(&homes, &chat, &none, Span::of(1010)).unwrap();
        assert_eq!(by_folder.id, "g-1");
        assert!(
            by_time(
                &homes,
                &chat,
                &HashSet::from(["g-1".into()]),
                Span::of(1010)
            )
            .is_none()
        );
        assert!(by_time(&homes, &chat, &none, Span::of(9000)).is_none());
        assert_eq!(
            turn_model(&db),
            Some(("grok-4.7".into(), Some("high".into())))
        );
        // A pick since its last turn wins; an effort of another model doesn't.
        let dir = db.parent().unwrap();
        std::fs::write(dir.join("grok-session-model"), "grok-4.6").unwrap();
        std::fs::write(dir.join("grok-session-effort"), "grok-4.6\nlow").unwrap();
        assert_eq!(
            turn_model(&db),
            Some(("grok-4.6".into(), Some("low".into())))
        );
        std::fs::write(dir.join("grok-session-effort"), "grok-4.7\nhigh").unwrap();
        assert_eq!(turn_model(&db), Some(("grok-4.6".into(), None)));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn each_models_effort_is_read_by_its_own_name() {
        let turn =
            |id: &str| json!({ "modelId": "m", "parameters": [{ "id": id, "value": "max" }] });
        for id in ["effort", "reasoning", "reasoning_effort"] {
            assert_eq!(
                turn_model_of(&turn(id)),
                Some(("m".into(), Some("max".into()))),
                "{id}"
            );
        }
        assert_eq!(turn_model_of(&turn("fast")), Some(("m".into(), None)));
        assert_eq!(turn_model_of(&json!({ "modelId": "" })), None);
    }

    #[test]
    fn a_grok_chat_reads_as_cursors_does() {
        use crate::agents::integrations::DbChat;
        let home = scratch("grok-read");
        let user = json!({ "role": "user", "content": [{ "type": "text", "text": "<user_query>\nhi\n</user_query>" }] });
        let answer =
            json!({ "role": "assistant", "content": [{ "type": "text", "text": "pong" }] });
        let db = session(&home, "g-1", "/w", 1, json!({}), &[user, answer]);
        let conn = crate::agents::cursor::open_read_only(&db).unwrap();
        let mut kept = crate::agents::integrations::cursor::db::CursorDb::grok();
        kept.read("g-1", &conn).unwrap();
        let roles: Vec<_> = kept
            .rows()
            .iter()
            .map(|r| r["role"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            roles,
            ["user", "assistant"],
            "the root blob isn't a message"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
