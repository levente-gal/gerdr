//! How full an OpenCode chat's context is: what its last answer sent, by
//! the `tokens` OpenCode keeps on each assistant message, in its model's
//! window as OpenCode's models list (`~/.cache/opencode/models.json`) says.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

use serde::Deserialize;
use serde_json::Value;

use crate::ai_work::context::{Context, num};

/// The context of OpenCode chat `id` in database `db`: its last answer's
/// input, read and written cache. Older chats are in `message`, newer ones
/// in `session_message`.
pub(crate) fn context(db: &Path, id: &str) -> Option<Context> {
    let conn = crate::agents::cursor::open_read_only(db).ok()?;
    let tables = [
        "SELECT data FROM message WHERE session_id = ?1 ORDER BY time_created DESC LIMIT 50",
        "SELECT data FROM session_message WHERE session_id = ?1 ORDER BY seq DESC LIMIT 50",
    ];
    let models = models_json();
    tables.iter().find_map(|sql| {
        let mut rows = conn.prepare(sql).ok()?;
        let datas = rows.query_map([id], |r| r.get::<_, String>(0)).ok()?;
        let mut datas = datas.flatten();
        datas.find_map(|data| used(&serde_json::from_str(&data).ok()?, models.as_deref()))
    })
}

/// The context message `data` says it sent, when it has tokens, in the
/// window `models` (OpenCode's models list) gives its model.
fn used(data: &Value, models: Option<&Path>) -> Option<Context> {
    let t = &data["tokens"];
    let used = num(&t["input"]) + num(&t["cache"]["read"]) + num(&t["cache"]["write"]);
    // v2 names the model in `model`, v1 beside the tokens.
    let model = &data["model"];
    let provider = (model["providerID"].as_str()).or(data["providerID"].as_str());
    let model = (model["id"].as_str()).or(data["modelID"].as_str());
    let window = (models.zip(provider).zip(model)).and_then(|((path, p), m)| window(path, p, m));
    (used > 0).then_some(Context { used, window })
}

/// Where OpenCode keeps its models list: its cache folder.
fn models_json() -> Option<PathBuf> {
    let cache = (std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from))
        .filter(|dir| dir.is_absolute())
        .or_else(|| crate::home_dir().map(|home| home.join(".cache")))?;
    Some(cache.join("opencode/models.json"))
}

#[derive(Deserialize)]
struct Provider {
    #[serde(default)]
    models: HashMap<String, Model>,
}

#[derive(Deserialize)]
struct Model {
    limit: Option<Limit>,
}

#[derive(Deserialize)]
struct Limit {
    context: Option<u64>,
}

/// Windows by provider and model, read from a models list as it was then.
type Windows = HashMap<(String, String), u64>;

/// The window of `provider`'s `model` in the models list at `path`, read
/// again only when it changed (it is megabytes; OpenCode renews it now and
/// then). A model it doesn't list (one of the user's config) has none.
fn window(path: &Path, provider: &str, model: &str) -> Option<u64> {
    static READ: Mutex<Option<(PathBuf, SystemTime, Windows)>> = Mutex::new(None);
    let at = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    if !matches!(&*read, Some((p, t, _)) if p == path && *t == at) {
        let text = std::fs::read(path).ok()?;
        let list: HashMap<String, Provider> = serde_json::from_slice(&text).ok()?;
        let windows = (list.into_iter())
            .flat_map(|(p, provider)| {
                (provider.models.into_iter()).filter_map(move |(m, model)| {
                    let window = model.limit?.context.filter(|w| *w > 0)?;
                    Some(((p.clone(), m), window))
                })
            })
            .collect();
        *read = Some((path.to_owned(), at, windows));
    }
    let (_, _, windows) = read.as_ref()?;
    windows
        .get(&(provider.to_owned(), model.to_owned()))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(name: &str, sql: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("opencode.db");
        let _ = std::fs::remove_file(&db);
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
        db
    }

    #[test]
    fn an_opencode_chat_says_its_last_answers_tokens() {
        let db = db(
            "opencode-context",
            "CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
             CREATE TABLE session_message (id TEXT, session_id TEXT, seq INTEGER, data TEXT);
             INSERT INTO message VALUES ('m1', 'ses_a', 1, '{\"role\":\"assistant\",\"tokens\":{\"input\":9,\"cache\":{\"read\":1000,\"write\":0}}}');
             INSERT INTO message VALUES ('m2', 'ses_a', 2, '{\"role\":\"assistant\",\"tokens\":{\"input\":251,\"output\":52,\"cache\":{\"read\":75904,\"write\":10}}}');
             INSERT INTO message VALUES ('m3', 'ses_a', 3, '{\"role\":\"user\"}');
             INSERT INTO session_message VALUES ('s1', 'ses_b', 1, '{\"tokens\":{\"input\":622,\"cache\":{\"read\":105088}}}');
             INSERT INTO session_message VALUES ('s2', 'ses_b', 2, '{\"finish\":\"stop\"}');",
        );
        let at = |id| context(&db, id).map(|c| c.used);
        assert_eq!(at("ses_a"), Some(76165));
        assert_eq!(at("ses_b"), Some(105710));
        assert_eq!(at("ses_none"), None);
    }

    #[test]
    fn the_models_list_gives_the_window() {
        let dir =
            std::env::temp_dir().join(format!("gerdr-opencode-models-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let models = dir.join("models.json");
        std::fs::write(
            &models,
            r#"{"openai": {"id": "openai", "models": {
                 "gpt-5.6-sol": {"limit": {"context": 1050000, "input": 922000, "output": 128000}},
                 "embed": {"limit": {"context": 0}}, "bare": {}}},
               "opencode": {"models": {"big-pickle": {"limit": {"context": 200000}}}}}"#,
        )
        .unwrap();
        let v2 = serde_json::json!({ "model": { "providerID": "openai", "id": "gpt-5.6-sol" },
            "tokens": { "input": 100, "cache": { "read": 900 } } });
        let v1 = serde_json::json!({ "providerID": "opencode", "modelID": "big-pickle",
            "tokens": { "input": 5 } });
        let mine = serde_json::json!({ "providerID": "openai", "modelID": "bare",
            "tokens": { "input": 5 } });
        let window = |data: &Value| used(data, Some(&models)).and_then(|c| c.window);
        assert_eq!(used(&v2, Some(&models)).map(|c| c.used), Some(1000));
        assert_eq!(window(&v2), Some(1_050_000));
        assert_eq!(window(&v1), Some(200_000));
        assert_eq!(window(&mine), None);
        assert_eq!(used(&v2, None).and_then(|c| c.window), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
