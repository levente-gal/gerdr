//! A Cursor chat in its `store.db`, read by what changed since the last
//! read: a blob is named by its content, so only new ones are read. Each
//! subagent it starts is a chat of its own beside it, read the same way.

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::agents::integrations::{
    DbChat,
    common::files::{Stamp, with_wal},
};

/// What of a Cursor chat was read.
#[derive(Default)]
pub struct CursorDb {
    /// The messages, by rowid and id.
    rows: BTreeMap<(i64, String), Value>,
    /// Every blob's id by rowid, a message or not, as last read. Blobs are
    /// named by their content: a rowid with the same id is the same blob.
    blobs: HashMap<i64, String>,
    /// The subagents its `Task` calls started, by call.
    children: HashMap<String, Child>,
    /// The chats beside it, by id: the chat and call each is a subagent
    /// of, None for one that is none. Looked in for a running call's
    /// subagent, which only its result names.
    beside: HashMap<String, Option<(String, String)>>,
    /// A call runs whose subagent wasn't found yet.
    unfound: bool,
    /// It is a Grok session's `session.sqlite`: the same blobs, kept in
    /// `cursorDiskKV` as `agentKv:blob:<id>`.
    grok: bool,
}

/// A subagent's chat, in a database of its own.
struct Child {
    id: String,
    path: PathBuf,
    db: CursorDb,
    /// Its database and WAL when last read; None: not read yet.
    stamp: Option<[Option<Stamp>; 2]>,
}

impl DbChat for CursorDb {
    fn read(&mut self, id: &str, conn: &rusqlite::Connection) -> Result<(), String> {
        self.cursor(conn).map_err(|err| err.to_string())?;
        // shortcut: Grok's subagents aren't read; read them when its chat shows them.
        if self.grok {
            return Ok(());
        }
        // `chats/<folder>/<id>/store.db`: its subagents are in `<folder>`.
        let folder = conn
            .path()
            .map(Path::new)
            .and_then(|db| db.parent()?.parent());
        if let Some(folder) = folder {
            self.subagents(folder, id);
        }
        Ok(())
    }

    /// The rows, a `Task` call given its subagent's rows, once read, as
    /// `subagent`.
    fn rows(&self) -> Vec<Cow<'_, Value>> {
        (self.rows.values())
            .map(|row| {
                if !parts(row).any(|part| self.child(part).is_some()) {
                    return Cow::Borrowed(row);
                }
                let mut row = row.clone();
                for part in row["content"].as_array_mut().into_iter().flatten() {
                    if let Some(child) = self.child(part) {
                        let rows = child.db.rows().into_iter().map(Cow::into_owned);
                        part["subagent"] = Value::Array(rows.collect());
                    }
                }
                Cow::Owned(row)
            })
            .collect()
    }

    fn others_changed(&self) -> bool {
        self.unfound
            || (self.children.values()).any(|child| {
                child.stamp.is_some()
                    && (with_wal(&child.path).ok() != child.stamp || child.db.others_changed())
            })
    }
}

impl CursorDb {
    /// What of a Grok session was read.
    pub(crate) fn grok() -> Self {
        Self {
            grok: true,
            ..Self::default()
        }
    }

    /// The subagent tool call `part` started, once read.
    fn child(&self, part: &Value) -> Option<&Child> {
        let child = self.children.get(part["toolCallId"].as_str()?)?;
        child.stamp.is_some().then_some(child)
    }

    /// Read what changed in the subagents chat `own`'s `Task` calls
    /// started, each a chat in `folder`: named by the call's result, or
    /// while it runs, by the subagent's own meta.
    fn subagents(&mut self, folder: &Path, own: &str) {
        let mut calls = Vec::new();
        let mut named = HashMap::new();
        let mut done = HashSet::new();
        let mut last_user = None;
        for (n, row) in self.rows.values().enumerate() {
            match row["role"].as_str() {
                Some("assistant") => calls.extend(
                    (parts(row).filter(|part| is_task(part)))
                        .filter_map(|part| Some((part["toolCallId"].as_str()?.to_owned(), n))),
                ),
                Some("tool") => {
                    let output = &row["providerOptions"]["cursor"]["highLevelToolCallResult"];
                    let child = output["output"]["success"]["agentId"].as_str();
                    for call in parts(row).filter_map(|part| part["toolCallId"].as_str()) {
                        done.insert(call.to_owned());
                        if let Some(child) = child {
                            named.insert(call.to_owned(), child.to_owned());
                        }
                    }
                }
                Some("user") => last_user = Some(n),
                _ => {}
            }
        }
        if calls.iter().any(|(call, _)| !named.contains_key(call)) {
            self.look_beside(folder, own);
        }
        self.unfound = false;
        let mut found = HashMap::new();
        for (call, n) in calls {
            let by_meta = || {
                let mut beside = self.beside.iter();
                let of = |(_, of): &(&String, &Option<(String, String)>)| {
                    of.as_ref().is_some_and(|(p, c)| p == own && *c == call)
                };
                beside.find(of).map(|(id, _)| id.clone())
            };
            match named.get(&call).cloned().or_else(by_meta) {
                // A chat naming itself would read itself without end.
                Some(child) if child != own => _ = found.insert(call, child),
                Some(_) => {}
                // An older call cut short has no result either, but a user
                // message came after it.
                None => self.unfound |= !done.contains(&call) && last_user.is_none_or(|u| u < n),
            }
        }
        self.children
            .retain(|call, child| found.get(call) == Some(&child.id));
        for (call, id) in found {
            let child = self.children.entry(call).or_insert_with(|| Child {
                path: folder.join(&id).join("store.db"),
                id,
                db: CursorDb::default(),
                stamp: None,
            });
            let Ok(now) = with_wal(&child.path) else {
                continue;
            };
            if child.stamp == Some(now) && !child.db.others_changed() {
                continue;
            }
            let read = crate::agents::cursor::open_read_only(&child.path)
                .map_err(|err| err.to_string())
                .and_then(|conn| child.db.read(&child.id, &conn));
            match read {
                Ok(()) => child.stamp = Some(now),
                // One subagent unread leaves the chat as it is: its call shows.
                Err(err) => {
                    tracing::warn!("agent chat: can't read Cursor subagent {}: {err}", child.id)
                }
            }
        }
    }

    /// Note whose subagent each chat in `folder` not looked at yet is, as
    /// its meta says; one whose meta can't be read is looked at again.
    fn look_beside(&mut self, folder: &Path, own: &str) {
        let Ok(dirs) = std::fs::read_dir(folder) else {
            return;
        };
        for dir in dirs.flatten() {
            let Some(id) = dir.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if id == own || self.beside.contains_key(&id) {
                continue;
            }
            let db = dir.path().join("store.db");
            let Some(meta) =
                (crate::agents::cursor::open_read_only(&db).ok()).and_then(|c| meta(&c))
            else {
                continue;
            };
            let info = &meta["subagentInfo"];
            let of = (info["parentAgentId"].as_str())
                .zip(info["toolCallId"].as_str())
                .map(|(parent, call)| (parent.to_owned(), call.to_owned()));
            self.beside.insert(id, of);
        }
    }

    fn cursor(&mut self, conn: &rusqlite::Connection) -> rusqlite::Result<()> {
        let (ids, data) = match self.grok {
            false => (
                "SELECT rowid, id FROM blobs",
                "SELECT rowid, id, data FROM blobs WHERE rowid >= ?1",
            ),
            true => (
                GROK_IDS,
                "SELECT rowid, key, value FROM cursorDiskKV \
                 WHERE rowid >= ?1 AND key LIKE 'agentKv:blob:%'",
            ),
        };
        let mut ids = conn.prepare(ids)?;
        let alive = (ids.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?)
            .collect::<rusqlite::Result<HashMap<i64, String>>>()?;
        self.rows
            .retain(|(rowid, id), _| alive.get(rowid) == Some(id));
        let new: HashSet<i64> = (alive.iter())
            .filter(|(rowid, id)| self.blobs.get(rowid) != Some(id))
            .map(|(rowid, _)| *rowid)
            .collect();
        // New blobs come last: one scan from the first of them.
        if let Some(from) = new.iter().min() {
            let mut data = conn.prepare(data)?;
            let mut rows = data.query([from])?;
            while let Some(row) = rows.next()? {
                let rowid: i64 = row.get(0)?;
                // Some blobs are encrypted, or aren't messages at all.
                let (true, Ok(id), Ok(bytes)) = (
                    new.contains(&rowid),
                    row.get::<_, String>(1),
                    row.get::<_, Vec<u8>>(2),
                ) else {
                    continue;
                };
                if let Ok(blob) = serde_json::from_slice::<Value>(&bytes)
                    && blob["role"].is_string()
                {
                    self.rows.insert((rowid, id), blob);
                }
            }
        }
        self.blobs = alive;
        Ok(())
    }
}

/// The blobs of a Grok session, by rowid.
const GROK_IDS: &str = "SELECT rowid, key FROM cursorDiskKV WHERE key LIKE 'agentKv:blob:%'";

/// What chat database `conn` says of itself, in its `meta` (hex JSON).
fn meta(conn: &rusqlite::Connection) -> Option<Value> {
    let hex: String = conn
        .query_row("SELECT value FROM meta WHERE key = '0'", [], |r| r.get(0))
        .ok()?;
    serde_json::from_slice(&crate::ai_work::usage::from_hex(&hex)?).ok()
}

/// The parts of message `row`.
fn parts(row: &Value) -> impl Iterator<Item = &Value> {
    row["content"].as_array().into_iter().flatten()
}

/// Whether message part `part` calls a subagent: Cursor's `Task`, called
/// by name.
fn is_task(part: &Value) -> bool {
    part["type"] == "tool-call"
        && (part["toolName"] == "Task"
            || part["toolName"] == "CallDynamicTool" && part["args"]["toolName"] == "Task")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_chat_reads_only_blobs_it_has_not() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE blobs (id TEXT PRIMARY KEY, data BLOB);
             INSERT INTO blobs VALUES ('a', CAST('{\"role\":\"user\",\"n\":1}' AS BLOB));
             INSERT INTO blobs VALUES ('root', CAST('{\"tree\":1}' AS BLOB));
             INSERT INTO blobs VALUES ('b', CAST('{\"role\":\"assistant\",\"n\":2}' AS BLOB));",
        )
        .unwrap();
        let mut kept = CursorDb::default();
        let ns = |kept: &CursorDb| -> Vec<i64> {
            (kept.rows().iter())
                .map(|r| r["n"].as_i64().unwrap())
                .collect()
        };
        kept.read("c", &conn).unwrap();
        assert_eq!(ns(&kept), [1, 2]);
        // The last blob gone and another one in its rowid.
        conn.execute_batch(
            "DELETE FROM blobs WHERE id = 'b';
             INSERT INTO blobs VALUES ('c', CAST('{\"role\":\"assistant\",\"n\":3}' AS BLOB));",
        )
        .unwrap();
        kept.read("c", &conn).unwrap();
        assert_eq!(ns(&kept), [1, 3]);
    }

    /// A chat database at `chats/f/<id>/store.db` under `dir`, with meta
    /// `meta` and messages `rows`.
    fn chat_db(dir: &Path, id: &str, meta: Value, rows: &[Value]) -> rusqlite::Connection {
        let path = dir.join("chats/f").join(id).join("store.db");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE blobs (id TEXT PRIMARY KEY, data BLOB);
             CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);",
        )
        .unwrap();
        let hex: String = (meta.to_string().bytes())
            .map(|b| format!("{b:02x}"))
            .collect();
        conn.execute("INSERT INTO meta VALUES ('0', ?1)", [hex])
            .unwrap();
        rows.iter().for_each(|row| add(&conn, row));
        conn
    }

    fn add(conn: &rusqlite::Connection, row: &Value) {
        let data = row.to_string().into_bytes();
        let id = format!(
            "{:x}",
            data.len() * 31 + data.iter().map(|&b| b as usize).sum::<usize>()
        );
        conn.execute(
            "INSERT INTO blobs VALUES (?1, ?2)",
            rusqlite::params![id, data],
        )
        .unwrap();
    }

    fn says(role: &str, text: &str) -> Value {
        serde_json::json!({ "role": role, "content": [{ "type": "text", "text": text }] })
    }

    #[test]
    fn a_subagent_is_read_from_its_own_chat_under_its_call() {
        use crate::{
            ai_work::AgentKind,
            chat::{Item, parse::snapshot},
        };
        let dir = std::env::temp_dir().join(format!("gerdr-cursor-sub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let task = serde_json::json!({ "role": "assistant", "content": [{
            "type": "tool-call", "toolCallId": "c1", "toolName": "CallDynamicTool",
            "args": { "toolName": "Task", "arguments": { "description": "Find it", "prompt": "Find it." } }
        }]});
        let parent = chat_db(
            &dir,
            "p",
            serde_json::json!({}),
            &[says("user", "<user_query>Go</user_query>"), task],
        );
        // Another chat beside it, no subagent.
        chat_db(&dir, "other", serde_json::json!({ "name": "x" }), &[]);
        let mut kept = CursorDb::default();
        kept.read("p", &parent).unwrap();
        assert!(
            kept.others_changed(),
            "its call runs, its subagent not found"
        );
        let info =
            serde_json::json!({ "subagentInfo": { "parentAgentId": "p", "toolCallId": "c1" } });
        let child = chat_db(
            &dir,
            "kid",
            info,
            &[says("user", "<user_query>Find it.</user_query>")],
        );
        kept.read("p", &parent).unwrap();
        assert!(!kept.others_changed());
        let items = |kept: &CursorDb| {
            let rows = kept.rows();
            snapshot(AgentKind::Cursor, rows.iter().map(|r| &**r))
        };
        let shown = |items: &[Item]| match items {
            [
                Item::User { .. },
                Item::Subagent {
                    title,
                    items,
                    output,
                    ..
                },
            ] => (title.clone(), items.len(), output.is_some()),
            other => panic!("{other:?}"),
        };
        assert_eq!(shown(&items(&kept)), ("Find it".into(), 1, false));
        // It goes on, its parent's database as it was.
        add(&child, &says("assistant", "Found"));
        assert!(kept.others_changed());
        kept.read("p", &parent).unwrap();
        assert_eq!(shown(&items(&kept)), ("Find it".into(), 2, false));
        // Its result names it.
        add(
            &parent,
            &serde_json::json!({ "role": "tool", "content": [{
            "type": "tool-result", "toolCallId": "c1", "toolName": "CallDynamicTool", "result": "Found"
        }], "providerOptions": { "cursor": { "highLevelToolCallResult": {
            "output": { "success": { "agentId": "kid" } } } } } }),
        );
        kept.read("p", &parent).unwrap();
        assert_eq!(shown(&items(&kept)), ("Find it".into(), 2, true));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_call_cut_short_waits_for_no_subagent() {
        let dir = std::env::temp_dir().join(format!("gerdr-cursor-cut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let task = serde_json::json!({ "role": "assistant", "content": [{
            "type": "tool-call", "toolCallId": "c1", "toolName": "Task", "args": {}
        }]});
        let conn = chat_db(
            &dir,
            "p",
            serde_json::json!({}),
            &[task, says("user", "stop")],
        );
        let mut kept = CursorDb::default();
        kept.read("p", &conn).unwrap();
        assert!(!kept.others_changed());
        std::fs::remove_dir_all(&dir).ok();
    }
}
