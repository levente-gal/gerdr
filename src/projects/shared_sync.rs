//! Keeping a project and its shared file together (see `shared`). Each
//! item of the file (a workflow key, the start commands, a workspace) is
//! set three ways: as the file says now, as it said when the user last
//! took or ported it (the base, kept in the user's project file), and as
//! the user's project holds it. Then one rule:
//!
//! - the team changed it, the user didn't: taken, quietly;
//! - the user changed it, the team didn't: the user's stays, marked
//!   Changed (Only yours when the file never had it), to Port to shared;
//! - both changed it: the user's stays, marked Shared changed, to Take
//!   shared.
//!
//! Only Port to shared writes the file, an item at a time, as the user
//! confirms what it changes. Sides are never items: they aren't shared.
//!
//! What features run on their own (`shared::LIVE`) they read from the file
//! in their own folder (ADR 0030): the user's side of those is the file's
//! lists over theirs, as features get them, and a team change to them
//! isn't taken, nor marked: there is nothing to take.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

use serde_json::Value;

use super::{
    Kind, Project, WorkspaceRecord,
    settings::ProjectSettings,
    shared::{self, FILE, Shared, SharedWorkflow, SharedWorkspace},
};

/// An item's value in each of the three, by its key.
pub type Items = BTreeMap<String, Value>;

/// The key of a workflow key's item: `workflow.verify`.
const WORKFLOW: &str = "workflow.";
/// The key of a workspace's item: `workspace api`, by its folder.
const WORKSPACE: &str = "workspace ";

/// The base a project meeting its shared file (`now`) for the first time
/// takes: the file without what the user hasn't set, so that is taken from
/// the file as a new project takes it, while what they set differently
/// stays theirs.
fn first_base(now: &Now) -> Shared {
    let mut base = now.shared.clone();
    let mine = items(&now.mine);
    for key in items(&base).into_keys().filter(|k| !mine.contains_key(k)) {
        if let Err(err) = put(&mut base, &key, None) {
            tracing::warn!("{err}");
        }
    }
    base
}

/// How long a project shows before its shared file is set against it:
/// till then its workspaces are still coming back.
const SHOWN_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// The key of the workspace on `dir`, relative to the home, of `kind`.
pub(crate) fn workspace_key(dir: &Path, kind: Kind) -> String {
    match kind {
        Kind::Project => format!("{WORKSPACE}{}", dir.display()),
        kind => {
            let word = serde_json::to_value(kind).ok();
            let word = word.as_ref().and_then(Value::as_str).unwrap_or("other");
            format!("{WORKSPACE}{} ({word})", dir.display())
        }
    }
}

/// The items of `shared`, but for its name and repositories: those are
/// the file's alone. An item at its default isn't there.
pub fn items(shared: &Shared) -> Items {
    let mut items = Items::new();
    let Ok(Value::Object(top)) = serde_json::to_value(shared) else {
        return items;
    };
    for (key, value) in top {
        match (key.as_str(), value) {
            ("name" | "repo" | "workspace", _) => {}
            ("workflow", Value::Object(keys)) => {
                items.extend(keys.into_iter().map(|(k, v)| (format!("{WORKFLOW}{k}"), v)));
            }
            (_, value) => {
                items.insert(key, value);
            }
        }
    }
    for ws in &shared.workspaces {
        if let Ok(value) = serde_json::to_value(ws) {
            items.insert(workspace_key(&ws.dir, ws.kind), value);
        }
    }
    items
}

/// Set item `key` of `shared` to `value`, or back to its default.
pub fn put(shared: &mut Shared, key: &str, value: Option<Value>) -> Result<(), String> {
    let bad = |err: serde_json::Error| format!("{key}: {err}");
    if key.starts_with(WORKSPACE) {
        let at = (shared.workspaces.iter()).position(|ws| workspace_key(&ws.dir, ws.kind) == key);
        let value = value.map(serde_json::from_value).transpose().map_err(bad)?;
        match (at, value) {
            (Some(i), Some(ws)) => shared.workspaces[i] = ws,
            (Some(i), None) => drop(shared.workspaces.remove(i)),
            (None, Some(ws)) => shared.workspaces.push(ws),
            (None, None) => {}
        }
        return Ok(());
    }
    let Value::Object(mut top) = serde_json::to_value(&*shared).map_err(bad)? else {
        return Err(format!("{key}: the shared file isn't a table"));
    };
    let (keys, name) = match key.strip_prefix(WORKFLOW) {
        Some(name) => {
            let workflow = top
                .entry("workflow")
                .or_insert_with(|| Value::Object(Default::default()));
            let Value::Object(keys) = workflow else {
                return Err(format!("{key}: workflow isn't a table"));
            };
            (keys, name)
        }
        None => (&mut top, key),
    };
    match value {
        Some(value) => drop(keys.insert(name.to_owned(), value)),
        None => drop(keys.remove(name)),
    }
    *shared = serde_json::from_value(Value::Object(top)).map_err(bad)?;
    Ok(())
}

/// How an item stands that differs, as marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The team changed it, and so did the user: Take shared.
    SharedChanged,
    /// The user changed it: Port to shared.
    Changed,
    /// The user's, the file never had it: Port to shared.
    OnlyYours,
}

impl Mark {
    pub fn word(self) -> &'static str {
        match self {
            Mark::SharedChanged => "Shared changed",
            Mark::Changed => "Changed",
            Mark::OnlyYours => "Only yours",
        }
    }
}

/// What to do of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// All three agree.
    Same,
    /// The user's and the file's agree: the base moves to them.
    Rebase,
    /// Only the team changed it: take the file's.
    Take,
    Mark(Mark),
}

/// What to do of item `key`, as the file has it now (`shared`), had it
/// (`base`) and the user has it (`mine`); `None` where it isn't.
pub fn step(key: &str, shared: Option<&Value>, base: Option<&Value>, mine: Option<&Value>) -> Step {
    let workspace = key.starts_with(WORKSPACE);
    if shared == mine {
        return if base == shared {
            Step::Same
        } else {
            Step::Rebase
        };
    }
    if shared != base {
        // Features read it from the file: the base only follows.
        if shared::LIVE.contains(&key) {
            return Step::Rebase;
        }
        // A workspace the team dropped isn't closed unasked.
        if mine == base && !(workspace && shared.is_none()) {
            Step::Take
        } else {
            Step::Mark(Mark::SharedChanged)
        }
    } else if workspace && mine.is_none() {
        // Closed by the user: theirs to open again, not the team's loss.
        Step::Same
    } else if base.is_none() {
        Step::Mark(Mark::OnlyYours)
    } else {
        Step::Mark(Mark::Changed)
    }
}

/// What to do of each item that isn't the same in all three.
pub fn plan(shared: &Items, base: &Items, mine: &Items) -> Vec<(String, Step)> {
    let keys: BTreeSet<&String> = shared
        .keys()
        .chain(base.keys())
        .chain(mine.keys())
        .collect();
    keys.into_iter()
        .map(|key| {
            (
                key.clone(),
                step(key, shared.get(key), base.get(key), mine.get(key)),
            )
        })
        .filter(|(_, step)| *step != Step::Same)
        .collect()
}

/// What item `key` is called, for the user: a workspace by its label.
pub fn label(key: &str, values: &[Option<&Value>]) -> String {
    if key.starts_with(WORKSPACE) {
        let named = values
            .iter()
            .flatten()
            .find_map(|v| v.get("label")?.as_str());
        let dir = values.iter().flatten().find_map(|v| v.get("dir")?.as_str());
        return match named.filter(|n| !n.is_empty()).or(dir) {
            Some(name) => format!("workspace {name}"),
            None => key.to_owned(),
        };
    }
    match key {
        "before_start" => "start commands".into(),
        "after_stop" => "stop commands".into(),
        "tickets" => "ticket repositories".into(),
        "workflow.ignore" => "repositories left out".into(),
        "workflow.base" => "base branches".into(),
        "workflow.ship" => "how features ship".into(),
        "workflow.setup" => "setup commands".into(),
        "workflow.cleanup" => "cleanup commands".into(),
        "workflow.copy" => "files to copy".into(),
        "workflow.verify" => "checks".into(),
        "workflow.verify_timeout" => "the checks' time limit".into(),
        "workflow.run" => "sandbox commands".into(),
        "workflow.prepare" => "sandbox preparation".into(),
        "workflow.sandbox_outside" => "outside ports".into(),
        "workflow.sandbox_url" => "the sandbox's address".into(),
        "workflow.sandbox_pages" => "sandbox pages".into(),
        key => key.strip_prefix(WORKFLOW).unwrap_or(key).to_owned(),
    }
}

/// The entries of a workflow key kept by repository: a map's, or the names
/// in a list of them.
fn entries(value: Option<&Value>) -> BTreeMap<&str, &Value> {
    match value {
        Some(Value::Object(map)) => map.iter().map(|(k, v)| (k.as_str(), v)).collect(),
        Some(Value::Array(list)) => (list.iter())
            .filter_map(|v| Some((v.as_str()?, v)))
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// How each repository's entry of item `key` that differs stands: what
/// taking or porting the item changes. None for an item kept whole.
fn parts(
    key: &str,
    shared: Option<&Value>,
    base: Option<&Value>,
    mine: Option<&Value>,
) -> BTreeMap<String, Mark> {
    if !key.starts_with(WORKFLOW) {
        return BTreeMap::new();
    }
    let (shared, base, mine) = (entries(shared), entries(base), entries(mine));
    let names: BTreeSet<&str> = shared.keys().chain(mine.keys()).copied().collect();
    (names.into_iter())
        .filter_map(|name| {
            let of = |entries: &BTreeMap<&str, &Value>| entries.get(name).copied().cloned();
            let (shared, base, mine) = (of(&shared), of(&base), of(&mine));
            let mark = match step(key, shared.as_ref(), base.as_ref(), mine.as_ref()) {
                Step::Mark(mark) => mark,
                // Not taken yet: it waits on the user as well.
                Step::Take => Mark::SharedChanged,
                Step::Same | Step::Rebase => return None,
            };
            Some((name.to_owned(), mark))
        })
        .collect()
}

/// The most repositories an item's label names.
const NAMED: usize = 3;

/// `label`, with the repositories whose entries differ (`parts`).
fn with_parts(label: String, parts: &BTreeMap<String, Mark>) -> String {
    let name = |repo: &String| match repo.as_str() {
        crate::feature::verify::FEATURE_KEY => "whole feature".to_owned(),
        repo => repo.to_owned(),
    };
    match parts.len() {
        0 => label,
        n if n > NAMED => format!("{label} ({n} repositories)"),
        _ => {
            let names: Vec<String> = parts.keys().map(name).collect();
            format!("{label} ({})", names.join(", "))
        }
    }
}

/// The shared file `text` with item `key` set to `value`, or dropped:
/// only that item changes, the file's comments and the rest as they were.
pub fn ported(text: &str, key: &str, value: Option<&Value>) -> Result<String, String> {
    use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};
    let parse = |text: &str| {
        text.parse::<DocumentMut>()
            .map_err(|err| format!("{FILE}: {err}"))
    };
    let mut doc = parse(text)?;
    // The item as the file writes it, out of a file holding only it.
    let piece = match value {
        Some(value) => {
            let mut alone = Shared::default();
            put(&mut alone, key, Some(value.clone()))?;
            Some(parse(&shared::to_text(&alone)?)?)
        }
        None => None,
    };
    if key.starts_with(WORKSPACE) {
        let new = piece.and_then(|p| p.get("workspace")?.as_array_of_tables()?.get(0).cloned());
        let tables = doc
            .entry("workspace")
            .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .ok_or_else(|| format!("{FILE}: workspace isn't a list of tables"))?;
        let at = tables
            .iter()
            .position(|t| table_key(t).as_deref() == Some(key));
        match (at, new) {
            (Some(i), Some(table)) => {
                if let Some(old) = tables.get_mut(i) {
                    *old = table;
                }
            }
            (Some(i), None) => tables.remove(i),
            (None, Some(table)) => tables.push(table),
            (None, None) => {}
        }
        if tables.is_empty() {
            doc.remove("workspace");
        }
    } else if let Some(name) = key.strip_prefix(WORKFLOW) {
        let new = piece.and_then(|p| p.get("workflow")?.get(name).cloned());
        let workflow = doc
            .entry("workflow")
            .or_insert(Item::Table(Table::new()))
            .as_table_like_mut()
            .ok_or_else(|| format!("{FILE}: workflow isn't a table"))?;
        match new {
            Some(item) => drop(workflow.insert(name, item)),
            None => drop(workflow.remove(name)),
        }
        if workflow.is_empty() {
            doc.remove("workflow");
        }
    } else {
        match piece.and_then(|p| p.get(key).cloned()) {
            Some(item) => drop(doc.insert(key, item)),
            None => drop(doc.remove(key)),
        }
    }
    // Tables taken from the item's own file keep its places: number them
    // all again, in the order they come, so each writes where it sits.
    renumber(doc.as_table_mut(), &mut 1);
    Ok(doc.to_string())
}

/// Give `table`'s tables, and theirs, places one after the other from
/// `next`, as they come.
fn renumber(table: &mut toml_edit::Table, next: &mut usize) {
    for (_, item) in table.iter_mut() {
        let tables: Vec<&mut toml_edit::Table> = match item {
            toml_edit::Item::Table(t) => vec![t],
            toml_edit::Item::ArrayOfTables(a) => a.iter_mut().collect(),
            _ => continue,
        };
        for t in tables {
            if !t.is_implicit() {
                t.set_position(*next);
                *next += 1;
            }
            renumber(t, next);
        }
    }
}

/// The key of a `[[workspace]]` table of the file.
fn table_key(table: &toml_edit::Table) -> Option<String> {
    let dir = table.get("dir")?.as_str()?;
    let kind = match table.get("kind").and_then(|k| k.as_str()) {
        Some(kind) => serde_json::from_value(Value::String(kind.to_owned())).ok()?,
        None => Kind::Project,
    };
    Some(workspace_key(Path::new(dir), kind))
}

/// Item `key` at `value` as the file writes it, alone: for a preview.
fn piece_text(key: &str, value: Option<&Value>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    let mut alone = Shared::default();
    if put(&mut alone, key, Some(value.clone())).is_err() {
        return String::new();
    }
    let text = shared::to_text(&alone).unwrap_or_default();
    let lines = text
        .lines()
        .filter(|l| !l.starts_with('#') && *l != "name = \"\"");
    lines.collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// The lines of `new` set against `old`'s: `- ` gone, `+ ` come, `  `
/// kept, in order (a longest common run of lines kept).
pub fn line_diff(old: &str, new: &str) -> Vec<String> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // kept[i][j]: lines kept between a[i..] and b[j..].
    let mut kept = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            kept[i][j] = if a[i] == b[j] {
                kept[i + 1][j + 1] + 1
            } else {
                kept[i + 1][j].max(kept[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            (i, j) = (i + 1, j + 1);
        } else if i < a.len() && (j == b.len() || kept[i + 1][j] >= kept[i][j + 1]) {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    out
}

/// The most lines a Port to shared preview shows.
const PREVIEW_LINES: usize = 14;

/// What Port to shared changes in the file, as lines for its dialog: the
/// changed ones and a line around each.
pub(crate) fn preview(key: &str, shared: Option<&Value>, mine: Option<&Value>) -> String {
    let diff = line_diff(&piece_text(key, shared), &piece_text(key, mine));
    let near = |i: usize| {
        (i.saturating_sub(1)..=(i + 1).min(diff.len().saturating_sub(1)))
            .any(|k| !diff[k].starts_with("  "))
    };
    let shown: Vec<&String> = (0..diff.len())
        .filter(|&i| near(i))
        .map(|i| &diff[i])
        .collect();
    let mut lines: Vec<String> = shown
        .iter()
        .take(PREVIEW_LINES)
        .map(|l| l.to_string())
        .collect();
    if shown.len() > PREVIEW_LINES {
        lines.push(format!("… {} more lines", shown.len() - PREVIEW_LINES));
    }
    lines.join("\n")
}

/// An item of the shown project that differs from its shared file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedMark {
    pub key: String,
    pub label: String,
    pub mark: Mark,
    /// The repositories whose entries differ, for an item kept by
    /// repository: taking or porting it changes them all.
    pub parts: BTreeMap<String, Mark>,
    /// The user's workspace it is, for a workspace's item.
    pub record: Option<String>,
    /// The item as the file has it now, and had it when last taken or
    /// ported, and as the user has it; none where it isn't.
    pub shared: Option<Value>,
    pub base: Option<Value>,
    pub mine: Option<Value>,
}

/// When the shown project's shared file was last set against it.
#[derive(Debug)]
struct Watch {
    project: String,
    since: Instant,
    /// The file's change time then; `None` before the first time.
    stamp: Option<Option<SystemTime>>,
}

/// The shown project and its shared file, set side by side.
pub struct Now {
    pub id: String,
    name: String,
    pub home: PathBuf,
    shared: Shared,
    base: Option<Shared>,
    mine: Shared,
}

/// `mine` as features get it: the `shared::LIVE` keys of the file
/// `shared` over its own.
fn live_mine(shared: &Shared, mut mine: Shared) -> Shared {
    let mut w = super::Workflow::default();
    mine.workflow.apply(&mut w);
    shared.workflow.over(&mut w);
    mine.workflow = SharedWorkflow::of(&w);
    mine
}

impl Now {
    /// `project` beside its shared file in `home`, `None` without one; an
    /// error says what in the file is wrong. Its panes as the file has
    /// them, then or now, are its leaves from here: the bool says whether
    /// that changed `project`.
    pub fn read(
        project: &mut Project,
        home: PathBuf,
        agents: &BTreeMap<String, String>,
    ) -> Option<Result<(Now, bool), String>> {
        let shared = match shared::read(&home) {
            Ok(shared) => shared?,
            Err(err) => return Some(Err(err)),
        };
        let base = (project.shared_base.as_deref().cloned()).unwrap_or_else(|| shared.clone());
        let pinned = shared::with_look(agents, false, |look| {
            let mut pinned = false;
            for r in &mut project.workspaces {
                let Ok(rel) = shared::item_dir(r, &home) else {
                    continue;
                };
                let key = workspace_key(&rel, r.kind);
                for of in [&base, &shared] {
                    let ws =
                        (of.workspaces.iter()).find(|ws| workspace_key(&ws.dir, ws.kind) == key);
                    if let Some(ws) = ws {
                        pinned |= shared::pin(r, ws, &home, look);
                    }
                }
            }
            pinned
        });
        let now = Now {
            id: project.id.clone(),
            name: project.name.clone(),
            base: project.shared_base.as_deref().cloned(),
            mine: live_mine(&shared, shared::mine(project, &home, agents)),
            home,
            shared,
        };
        Some(Ok((now, pinned)))
    }

    /// What porting the user's item `key` changes in the shared file: what
    /// the item is called, and the lines; none when it is there as it is.
    pub fn porting(&self, key: &str) -> (String, Option<String>) {
        let (shared, mine) = (items(&self.shared), items(&self.mine));
        let name = label(key, &[mine.get(key), shared.get(key)]);
        let name = with_parts(name, &parts(key, shared.get(key), None, mine.get(key)));
        let body = preview(key, shared.get(key), mine.get(key));
        let body = (!body.is_empty())
            .then(|| format!("{body}\n\nCommit the file for the team to get it."));
        (name, body)
    }

    /// The shared file's lines against what it would be with every item of
    /// `marks` ported (see `line_diff`).
    pub fn compare(&self, marks: &[SharedMark]) -> Result<Vec<String>, String> {
        let path = self.home.join(FILE);
        let text = std::fs::read_to_string(&path)
            .map_err(|err| format!("Couldn't read {}: {err}", path.display()))?;
        let mine = items(&self.mine);
        let mut all = text.clone();
        for m in marks {
            all = ported(&all, &m.key, mine.get(&m.key))?;
        }
        Ok(line_diff(&text, &all))
    }

    fn items(&self) -> (Items, Items, Items) {
        let base = items(self.base.as_ref().unwrap_or(&self.shared));
        (items(&self.shared), base, items(&self.mine))
    }
}

/// The key of item workspace `r` of a project whose home is `home`.
pub fn item_key(r: &WorkspaceRecord, home: &Path) -> Option<String> {
    let rel = shared::item_dir(r, home).ok()?;
    Some(workspace_key(&rel, r.kind))
}

/// What the shell does after a sync step, in order.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Make the shown project's workspace `key` as the file says
    /// (`shared`), `base` as it said before: opened, closed, its tabs
    /// changed.
    Workspace {
        key: String,
        shared: Option<Box<SharedWorkspace>>,
        base: Option<Box<SharedWorkspace>>,
    },
    Notice(String),
    Error(String),
}

/// What a Take says of its `effects`: their notices, joined, and their
/// errors; and whether it can be undone, no workspace touched.
pub fn told(effects: &[Effect]) -> (String, Vec<String>, bool) {
    let (mut notices, mut errors, mut plain) = (Vec::new(), Vec::new(), true);
    for effect in effects {
        match effect {
            Effect::Notice(text) => notices.push(text.as_str()),
            Effect::Error(text) => errors.push(text.clone()),
            Effect::Workspace { .. } => plain = false,
        }
    }
    (notices.join("; "), errors, plain)
}

/// The shown project's sync with its shared file: its Home, when the file
/// was last set against it, what of it differs, and what the user was
/// told. The shell runs the effects it returns and saves the project.
#[derive(Default)]
pub struct SharedSync {
    /// The shown project's Home, asked again as its workspaces change.
    pub home: super::home::Shown,
    watch: Option<Watch>,
    marks: Vec<SharedMark>,
    /// The items marked Shared changed told so far, with the file's value
    /// then, so a toast tells only new ones.
    told: BTreeMap<String, Option<Value>>,
    /// Whether the marks are of a shared file: without one, none are.
    file: bool,
    /// The shared commands of each of the shown project's workspaces in
    /// the file, by record id (see `reboot::shared_commands`).
    commands: BTreeMap<String, Vec<String>>,
}

impl SharedSync {
    /// Whether project `id`, shown, is to be set against its file, whose
    /// change time is `stamp`: once it shows, then each time the file
    /// changes. Another project shown starts over, told nothing yet.
    pub fn due(&mut self, id: &str, stamp: Option<SystemTime>) -> bool {
        let watch = match &mut self.watch {
            Some(watch) if watch.project == id => watch,
            watch => {
                self.told.clear();
                watch.insert(Watch {
                    project: id.to_owned(),
                    since: Instant::now(),
                    stamp: None,
                })
            }
        };
        if watch.since.elapsed() < SHOWN_SETTLE || watch.stamp == Some(stamp) {
            return false;
        }
        watch.stamp = Some(stamp);
        true
    }

    pub fn marks(&self) -> &[SharedMark] {
        &self.marks
    }

    /// The mark of workspace `record`, if it has one.
    pub fn mark_of(&self, record: &str) -> Option<&SharedMark> {
        (self.marks.iter()).find(|m| m.record.as_deref() == Some(record))
    }

    pub fn clear(&mut self) {
        self.marks.clear();
        self.file = false;
        self.commands.clear();
    }

    /// The shared commands of workspace `record`, when it is in the file
    /// as last read: `None` when it isn't.
    pub fn shared_commands(&self, record: &str) -> Option<&[String]> {
        self.commands.get(record).map(Vec::as_slice)
    }

    /// Mark again what of `project` differs from its shared file (`now`).
    pub fn mark(&mut self, project: &Project, now: &Now) {
        self.commands = (project.workspaces.iter())
            .filter_map(|r| {
                let commands = super::reboot::shared_commands(&now.shared, r, &now.home)?;
                Some((r.id.clone(), commands))
            })
            .collect();
        let (shared, base, mine) = now.items();
        let records: BTreeMap<String, String> = (project.workspaces.iter())
            .filter_map(|r| Some((item_key(r, &now.home)?, r.id.clone())))
            .collect();
        self.marks = plan(&shared, &base, &mine)
            .into_iter()
            .filter(|(key, _)| !side_holds(project, &now.home, key))
            .filter_map(|(key, step)| {
                let mark = match step {
                    Step::Mark(mark) => mark,
                    // Not taken yet: it waits on the user as well.
                    Step::Take => Mark::SharedChanged,
                    Step::Same | Step::Rebase => return None,
                };
                let parts = parts(&key, shared.get(&key), base.get(&key), mine.get(&key));
                let name = label(&key, &[mine.get(&key), shared.get(&key)]);
                Some(SharedMark {
                    label: with_parts(name, &parts),
                    parts,
                    record: records.get(&key).cloned(),
                    shared: shared.get(&key).cloned(),
                    base: base.get(&key).cloned(),
                    mine: mine.get(&key).cloned(),
                    key,
                    mark,
                })
            })
            .collect();
        self.file = true;
    }

    /// Whether the shown project was last set against a shared file.
    pub fn has_file(&self) -> bool {
        self.file
    }

    /// The items marked Shared changed not told yet, by label; told from
    /// here. News is a file value not told before: an item of yours the
    /// team changes too, or one settled and changed again, is; one an Undo
    /// puts back as it was told isn't.
    pub fn news(&mut self) -> Vec<String> {
        let mut new = Vec::new();
        for m in (self.marks.iter()).filter(|m| m.mark == Mark::SharedChanged) {
            if self.told.get(&m.key) != Some(&m.shared) {
                self.told.insert(m.key.clone(), m.shared.clone());
                new.push(m.label.clone());
            }
        }
        new
    }

    /// Take what only the team changed in `project`'s shared file
    /// (`now`), quietly. A project meeting its file for the first time
    /// takes what the user hasn't set from it (see `first_base`): what they
    /// set differently stays theirs.
    pub fn sync(&mut self, project: &mut Project, now: &Now) -> Vec<Effect> {
        let first = now.base.is_none();
        let mut base = now.base.clone().unwrap_or_else(|| first_base(now));
        if first {
            tracing::info!("project {} takes its shared file as its base", now.id);
        }
        let (shared, mine) = (items(&now.shared), items(&now.mine));
        let old = items(&base);
        let (mut effects, mut taken) = (Vec::new(), Vec::new());
        for (key, step) in plan(&shared, &old, &mine) {
            if step == Step::Take {
                match take_item(project, now, &key) {
                    Ok(effect) => effects.extend(effect),
                    Err(err) => {
                        tracing::warn!("taking {key} of the shared file: {err}");
                        continue;
                    }
                }
                taken.push(label(&key, &[shared.get(&key), old.get(&key)]));
            } else if step != Step::Rebase {
                continue;
            }
            if let Err(err) = put(&mut base, &key, shared.get(&key).cloned()) {
                tracing::warn!("{err}");
            }
        }
        if first || Some(&base) != now.base.as_ref() {
            project.shared_base = Some(Box::new(base));
        }
        if !taken.is_empty() {
            let text = format!("Took {} from {}'s shared file", taken.join(", "), now.name);
            effects.push(Effect::Notice(text));
        }
        effects
    }

    /// Take item `key` of `project`'s shared file (`now`), or each one
    /// marked Shared changed (`None`), over the user's.
    pub fn take(&mut self, project: &mut Project, now: &Now, key: Option<String>) -> Vec<Effect> {
        let keys: Vec<String> = match key {
            Some(key) => vec![key],
            None => (self.marks.iter())
                .filter(|m| m.mark == Mark::SharedChanged)
                .map(|m| m.key.clone())
                .collect(),
        };
        let shared = items(&now.shared);
        let mut base = now.base.clone().unwrap_or_else(|| now.shared.clone());
        let (mut effects, mut taken, mut removed) = (Vec::new(), Vec::new(), Vec::new());
        for key in &keys {
            match take_item(project, now, key) {
                Ok(effect) => effects.extend(effect),
                Err(err) => {
                    let name = label(key, &[shared.get(key)]);
                    effects.push(Effect::Error(format!(
                        "Couldn't take {name} from the shared file: {err}"
                    )));
                    continue;
                }
            }
            if let Err(err) = put(&mut base, key, shared.get(key).cloned()) {
                tracing::warn!("{err}");
            }
            // Taking what the file doesn't have removes the user's own.
            let into = if shared.contains_key(key) {
                &mut taken
            } else {
                &mut removed
            };
            into.push(label(key, &[shared.get(key)]));
        }
        project.shared_base = Some(Box::new(base));
        if !taken.is_empty() {
            let text = format!("Took {} from {}'s shared file", taken.join(", "), now.name);
            effects.push(Effect::Notice(text));
        }
        if !removed.is_empty() {
            let text = format!(
                "Removed your {}: {}'s shared file has none",
                removed.join(", "),
                now.name
            );
            effects.push(Effect::Notice(text));
        }
        effects
    }
}

/// What Compare shows of `project`: its shared file's lines against what
/// porting all that differs makes of them, or without a file, every line
/// Share would write, as come. Whether it has a file comes with them.
pub fn compare(
    project: &Project,
    agents: &BTreeMap<String, String>,
) -> Result<(Vec<String>, bool), String> {
    let Some(home) = super::home::of(project) else {
        return Err(format!("{} has no workspace to share", project.name));
    };
    match beside(project, agents) {
        Some(Ok((now, sync))) => Ok((now.compare(sync.marks())?, true)),
        Some(Err(err)) => Err(err),
        None => {
            let (text, _) = shared::export_text(project, &home, agents)?;
            Ok((line_diff("", &text), false))
        }
    }
}

/// `project` beside its shared file, with what differs, for a client that
/// shows no project (`Gerdr::shared_now`); `None` without a file.
pub fn beside(
    project: &Project,
    agents: &BTreeMap<String, String>,
) -> Option<Result<(Now, SharedSync), String>> {
    let home = super::home::of(project)?;
    if !home.join(FILE).is_file() {
        return None;
    }
    let mut project = project.clone();
    let read = Now::read(&mut project, home, agents)?;
    Some(read.map(|(now, _)| {
        let mut sync = SharedSync::default();
        sync.mark(&project, &now);
        (now, sync)
    }))
}

/// What a Take or Port changed, for its toast's Undo to put back.
#[derive(Clone, Debug, PartialEq)]
pub struct Undo {
    pub project: String,
    /// The project's settings before, its base among them.
    pub was: ProjectSettings,
    /// Its settings after, base aside: Undo puts back only over these.
    pub after: ProjectSettings,
    /// A Port's file: where, its text before, and the text the Port wrote.
    pub file: Option<(PathBuf, String, String)>,
}

impl Undo {
    /// What `project` was before the action, as it is now: `after` is
    /// filled in once it is done.
    pub fn before(project: &Project) -> Self {
        Self {
            project: project.id.clone(),
            was: ProjectSettings::of(project),
            after: ProjectSettings::default(),
            file: None,
        }
    }

    /// Mark the action done in `project`.
    pub fn done(mut self, project: &Project) -> Self {
        self.after = bare(ProjectSettings::of(project));
        self
    }

    /// Put `project`'s settings back as they were, and a Port's file;
    /// refused when either changed since. What to say then.
    pub fn put_back(self, project: &mut Project) -> Result<&'static str, String> {
        if bare(ProjectSettings::of(project)) != self.after {
            return Err(super::press::CHANGED.into());
        }
        if let Some((path, before, wrote)) = &self.file {
            let file = crate::sys::paths::tilde(path, crate::home_dir().as_deref());
            let now = std::fs::read_to_string(path)
                .map_err(|err| format!("Couldn't read {file}: {err}"))?;
            if now != *wrote {
                return Err(format!("{file} changed since: nothing undone"));
            }
            std::fs::write(path, before).map_err(|err| format!("Couldn't write {file}: {err}"))?;
        }
        let base = self.was.shared_base.clone();
        self.was.apply(project);
        // `apply` keeps a base it is given none of; there was none.
        project.shared_base = base;
        Ok(match self.file {
            Some(_) => "The shared file and your settings are back as they were",
            None => "Your settings are back as they were",
        })
    }
}

/// Settings `s` without the base, which a sync may move on its own.
fn bare(s: ProjectSettings) -> ProjectSettings {
    ProjectSettings {
        shared_base: None,
        ..s
    }
}

/// Write the user's item `key` of `project` into its shared file (`now`),
/// and make it the base. Gives the file, what the item is called, and
/// how to undo it.
pub fn port(
    project: &mut Project,
    now: &Now,
    key: &str,
) -> Result<(PathBuf, String, Undo), String> {
    let mut undo = Undo::before(project);
    let mine = items(&now.mine).remove(key);
    let name = label(key, &[mine.as_ref()]);
    let path = now.home.join(FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|err| format!("Couldn't read {}: {err}", path.display()))?;
    let wrote = ported(&text, key, mine.as_ref())?;
    // What gerdr reads back has to be a shared file still.
    shared::parse(&wrote).map_err(|err| format!("{}: {err}", path.display()))?;
    std::fs::write(&path, &wrote)
        .map_err(|err| format!("Couldn't write {}: {err}", path.display()))?;
    undo.file = Some((path.clone(), text, wrote));
    let mut base = now.base.clone().unwrap_or_else(|| now.shared.clone());
    if let Err(err) = put(&mut base, key, mine) {
        tracing::warn!("{err}");
    }
    project.shared_base = Some(Box::new(base));
    Ok((path, name, undo.done(project)))
}

/// The moves (from, to) that put the ranked items in rank order; the
/// unranked ones stay among them.
pub fn order_moves(mut ranks: Vec<Option<usize>>) -> Vec<(usize, usize)> {
    let mut moves = Vec::new();
    loop {
        let slots: Vec<usize> = (0..ranks.len()).filter(|&i| ranks[i].is_some()).collect();
        let Some(k) = slots.windows(2).position(|p| ranks[p[0]] > ranks[p[1]]) else {
            return moves;
        };
        let (to, from) = (slots[k], slots[k + 1]);
        let rank = ranks.remove(from);
        ranks.insert(to, rank);
        moves.push((from, to));
    }
}

/// Whether one of `project`'s sides holds workspace item `key`: sides
/// aren't shared, so such an item is neither taken nor marked.
fn side_holds(project: &Project, home: &Path, key: &str) -> bool {
    (project.workspaces.iter()).any(|r| {
        shared::is_side(r, Some(home))
            && shared::relative(&r.dir, home).is_some_and(|rel| workspace_key(&rel, r.kind) == key)
    })
}

/// Take item `key` of the shared file (`now`) into `project`: a field at
/// once, a workspace as an effect. A workspace one of the user's sides
/// holds isn't taken: sides aren't shared.
fn take_item(project: &mut Project, now: &Now, key: &str) -> Result<Option<Effect>, String> {
    let value = items(&now.shared).remove(key);
    if key.starts_with(WORKSPACE) {
        if side_holds(project, &now.home, key) {
            return Err("it is one of your sides".into());
        }
        // One that doesn't read is no workspace dropped: nothing closes.
        let decode = |v: Option<Value>| {
            v.map(serde_json::from_value::<SharedWorkspace>)
                .transpose()
                .map_err(|err| format!("{key}: {err}"))
        };
        let base = now.base.as_ref().map(items).and_then(|mut b| b.remove(key));
        return Ok(Some(Effect::Workspace {
            key: key.to_owned(),
            shared: decode(value)?.map(Box::new),
            base: decode(base)?.map(Box::new),
        }));
    }
    let mut held = Shared {
        before_start: project.before_start.clone(),
        after_stop: project.after_stop.clone(),
        tickets: project.tickets.clone(),
        workflow: SharedWorkflow::of(&project.workflow),
        ..Default::default()
    };
    put(&mut held, key, value)?;
    project.before_start = held.before_start;
    project.after_stop = held.after_stop;
    project.tickets = held.tickets;
    held.workflow.apply(&mut project.workflow);
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn order_moves_put_the_files_tabs_in_its_order_and_leave_the_rest() {
        let mut tabs = vec![Some(1), None, Some(0), Some(2)];
        for (from, to) in order_moves(tabs.clone()) {
            let t = tabs.remove(from);
            tabs.insert(to, t);
        }
        assert_eq!(tabs, [Some(0), Some(1), None, Some(2)]);
        assert!(order_moves(vec![Some(0), None, Some(1)]).is_empty());
    }

    #[test]
    fn an_item_kept_by_repository_says_which_of_them_differ() {
        let shared = json!({"api": "main", "web": "main", "docs": "new"});
        let base = json!({"api": "main", "web": "main", "docs": "old"});
        let mine = json!({"api": "main", "web": "dev", "docs": "old", "cli": "dev"});
        let found = parts("workflow.base", Some(&shared), Some(&base), Some(&mine));
        let want = [
            ("cli", Mark::OnlyYours),
            ("docs", Mark::SharedChanged),
            ("web", Mark::Changed),
        ];
        assert_eq!(found, want.map(|(k, m)| (k.to_owned(), m)).into());
        assert_eq!(
            with_parts("base branches".into(), &found),
            "base branches (cli, docs, web)"
        );
        let ignored = parts("workflow.ignore", None, None, Some(&json!(["docs"])));
        assert_eq!(ignored, [("docs".to_owned(), Mark::OnlyYours)].into());
        // Kept whole: none is a repository's.
        assert!(parts("workflow.ship", None, None, Some(&json!("pr"))).is_empty());
        assert!(parts("workspace api", None, None, Some(&json!({"dir": "api"}))).is_empty());
    }

    #[test]
    fn a_home_with_no_repositories_is_no_difference_and_a_port_keeps_it() {
        let text = "name = \"app\"\nhome = true\n";
        let shared = shared::parse(text).unwrap();
        let mine = Shared {
            name: "app".into(),
            ..Default::default()
        };
        assert_eq!(items(&shared), items(&mine));
        for (key, value) in [
            ("before_start", Value::from("make db")),
            ("workflow.ignore", serde_json::json!(["x"])),
        ] {
            let out = ported(text, key, Some(&value)).unwrap();
            assert!(shared::parse(&out).unwrap().home, "{out}");
            let back = ported(&out, key, None).unwrap();
            assert!(shared::parse(&back).unwrap().home, "{back}");
        }
    }

    fn file() -> Shared {
        shared::parse(
            "name = \"app\"\nbefore_start = \"make db\"\n\n[workflow]\nignore = [\"dist\"]\n\
             [workflow.verify]\napi = [\"make test\"]\n\n[[workspace]]\nlabel = \"api\"\ndir = \"api\"\n\n\
             [[workspace.tab]]\nrows = [[\"zed\"], [\"make dev\"]]\n",
        )
        .unwrap()
    }

    #[test]
    fn items_are_keys_and_workspaces_but_not_the_name() {
        let items = items(&file());
        let keys: Vec<&str> = items.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "before_start",
                "workflow.ignore",
                "workflow.verify",
                "workspace api"
            ]
        );
        assert_eq!(items["workflow.ignore"], json!(["dist"]));
    }

    #[test]
    fn put_sets_and_drops_an_item() {
        let mut s = file();
        put(&mut s, "workflow.ignore", None).unwrap();
        put(
            &mut s,
            "workflow.cleanup",
            Some(json!({"api": ["rm -rf x"]})),
        )
        .unwrap();
        put(&mut s, "after_stop", Some(json!("make down"))).unwrap();
        assert!(s.workflow.ignore.is_empty());
        assert_eq!(s.workflow.cleanup["api"], ["rm -rf x"]);
        assert_eq!(s.after_stop, "make down");
        let ws = items(&s)["workspace api"].clone();
        put(&mut s, "workspace api", None).unwrap();
        assert!(s.workspaces.is_empty());
        put(&mut s, "workspace api", Some(ws)).unwrap();
        assert_eq!(s.workspaces, file().workspaces);
        // What was set is read back the same.
        assert_eq!(items(&s)["after_stop"], json!("make down"));
    }

    #[test]
    fn one_rule_for_each_item() {
        let (a, b, c) = (json!(1), json!(2), json!(3));
        let s = |shared, base, mine| step("verify", shared, base, mine);
        assert_eq!(s(Some(&a), Some(&a), Some(&a)), Step::Same);
        // Only the team changed it: taken.
        assert_eq!(s(Some(&b), Some(&a), Some(&a)), Step::Take);
        // Only the user: kept, to port.
        assert_eq!(s(Some(&a), Some(&a), Some(&b)), Step::Mark(Mark::Changed));
        assert_eq!(s(None, None, Some(&b)), Step::Mark(Mark::OnlyYours));
        // Both: kept, to take; both the same way: nothing to do.
        assert_eq!(
            s(Some(&b), Some(&a), Some(&c)),
            Step::Mark(Mark::SharedChanged)
        );
        assert_eq!(s(Some(&b), Some(&a), Some(&b)), Step::Rebase);
        let w = |shared, base, mine| step("workspace api", shared, base, mine);
        // A new shared workspace opens; one the team dropped is asked about.
        assert_eq!(w(Some(&a), None, None), Step::Take);
        assert_eq!(w(None, Some(&a), Some(&a)), Step::Mark(Mark::SharedChanged));
        // One the user closed is theirs to open again.
        assert_eq!(w(Some(&a), Some(&a), None), Step::Same);
        // What features read from the file is never taken nor marked for
        // it: the base only follows.
        for key in shared::LIVE {
            assert_eq!(step(key, Some(&b), Some(&a), Some(&a)), Step::Rebase);
            assert_eq!(step(key, Some(&b), Some(&a), Some(&c)), Step::Rebase);
        }
        assert_eq!(
            step("workflow.copy", Some(&b), Some(&a), Some(&a)),
            Step::Take
        );
    }

    #[test]
    fn porting_changes_only_its_item() {
        let text = "# The team's.\nname = \"app\"\n\n[workflow]\n# Kept.\nignore = [\"dist\"]\n\n\
                    [[workspace]]\nlabel = \"api\"\ndir = \"api\"\n\n[[workspace]]\nlabel = \"web\"\ndir = \"web\"\n";
        let verify = json!({"api": ["make test"]});
        let out = ported(text, "workflow.verify", Some(&verify)).unwrap();
        assert!(
            out.contains("# The team's.") && out.contains("# Kept."),
            "{out}"
        );
        assert_eq!(
            shared::parse(&out).unwrap().workflow.verify["api"],
            ["make test"]
        );
        let out = ported(&out, "workflow.ignore", None).unwrap();
        assert!(shared::parse(&out).unwrap().workflow.ignore.is_empty());
        let web = json!({"label": "Web", "dir": "web", "tab": [{"rows": [["npm run dev"]]}]});
        let out = ported(&out, "workspace web", Some(&web)).unwrap();
        let s = shared::parse(&out).unwrap();
        assert_eq!(
            (
                s.workspaces[0].label.as_str(),
                s.workspaces[1].label.as_str()
            ),
            ("api", "Web")
        );
        assert_eq!(s.workspaces[1].tabs[0].rows, [["npm run dev"]]);
        let out = ported(&out, "workspace api", None).unwrap();
        assert_eq!(shared::parse(&out).unwrap().workspaces.len(), 1);
        let out = ported(&out, "before_start", Some(&json!("make db"))).unwrap();
        assert_eq!(shared::parse(&out).unwrap().before_start, "make db");
    }

    #[test]
    fn a_diff_marks_lines_gone_and_come() {
        assert_eq!(
            line_diff("a\nb\nc", "a\nx\nc\nd"),
            ["  a", "- b", "+ x", "  c", "+ d"]
        );
        let p = preview(
            "before_start",
            Some(&json!("make db")),
            Some(&json!("make up")),
        );
        assert_eq!(
            p,
            "- before_start = \"make db\"\n+ before_start = \"make up\""
        );
    }

    use crate::projects::fixtures::{TempDir, project};

    /// A home holding `text` as its shared file.
    fn home(text: &str) -> TempDir {
        let tmp = TempDir::new();
        std::fs::create_dir_all(tmp.0.join(".gerdr")).unwrap();
        std::fs::write(tmp.0.join(FILE), text).unwrap();
        tmp
    }

    fn now(p: &mut Project, home: &Path) -> Now {
        Now::read(p, home.to_path_buf(), &BTreeMap::new())
            .unwrap()
            .unwrap()
            .0
    }

    /// A project the window doesn't show is set beside its file with a
    /// sync state of its own: taking and porting through it change the
    /// project and the file as they do for the shown one.
    #[test]
    fn a_project_beside_its_file_takes_and_ports_on_its_own() {
        let tmp = home("name = \"app\"\nbefore_start = \"make db\"\n");
        let mut p = project(&[&tmp.0]);
        p.after_stop = "make down".into();
        let read = |p: &Project| beside(p, &BTreeMap::new()).unwrap().unwrap();
        let keys = |p: &Project| (read(p).1.marks().iter()).map(|m| m.key.clone()).collect::<Vec<_>>();
        assert!(keys(&p).contains(&"before_start".to_owned()), "{:?}", keys(&p));
        let (now, mut sync) = read(&p);
        sync.take(&mut p, &now, Some("before_start".into()));
        assert_eq!(p.before_start, "make db");
        let (now, _) = read(&p);
        port(&mut p, &now, "after_stop").unwrap();
        let file = std::fs::read_to_string(tmp.0.join(FILE)).unwrap();
        assert!(file.contains("make down"), "{file}");
        let left = keys(&p);
        assert!(!left.iter().any(|k| k == "before_start" || k == "after_stop"), "{left:?}");
    }

    #[test]
    fn compare_shows_the_file_with_all_that_differs_ported() {
        let tmp = home("name = \"app\"\nbefore_start = \"make db\"\n");
        let mut p = project(&[]);
        let n = now(&mut p, &tmp.0);
        let mut sync = SharedSync::default();
        sync.sync(&mut p, &n);
        p.before_start = "make up".into();
        p.after_stop = "make down".into();
        let n = now(&mut p, &tmp.0);
        sync.mark(&p, &n);
        let before = (sync.marks().iter())
            .find(|m| m.key == "before_start")
            .unwrap();
        assert_eq!(
            (before.shared.clone(), before.mine.clone()),
            (Some(json!("make db")), Some(json!("make up")))
        );
        let lines = n.compare(sync.marks()).unwrap();
        assert!(
            lines.contains(&"- before_start = \"make db\"".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"+ before_start = \"make up\"".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"+ after_stop = \"make down\"".to_owned()),
            "{lines:?}"
        );
        assert!(sync.has_file());
        sync.clear();
        assert!(!sync.has_file());
    }

    #[test]
    fn a_project_made_from_its_file_takes_the_commands_features_run() {
        let tmp = home(
            "name = \"app\"\n\n[workflow.verify]\napi = [\"make test\"]\n\n\
             [workflow.setup]\napi = [\"npm ci\"]\n\n[workflow.copy]\napi = [\".env\"]\n",
        );
        let mut p = project(&[]);
        p.take_shared(&shared::read(&tmp.0).unwrap().unwrap());
        assert_eq!(p.workflow.verify["api"], ["make test"]);
        assert_eq!(p.workflow.setup["api"], ["npm ci"]);
        assert_eq!(p.workflow.copy["api"], [".env"]);
        let mut sync = SharedSync::default();
        let n = now(&mut p, &tmp.0);
        assert_eq!(sync.sync(&mut p, &n), []);
        sync.mark(&p, &n);
        assert_eq!(sync.marks(), []);
    }

    #[test]
    fn a_team_change_to_what_features_run_is_neither_taken_nor_marked() {
        let tmp = home("name = \"app\"\n\n[workflow.verify]\napi = [\"make test\"]\n");
        let mut p = project(&[]);
        p.take_shared(&shared::read(&tmp.0).unwrap().unwrap());
        // The user's own list for a repository the file doesn't name.
        p.workflow
            .verify
            .insert("web".into(), vec!["npm test".into()]);
        std::fs::write(
            tmp.0.join(FILE),
            "name = \"app\"\n\n[workflow.verify]\napi = [\"make test\", \"make lint\"]\n",
        )
        .unwrap();
        let mut sync = SharedSync::default();
        let n = now(&mut p, &tmp.0);
        assert_eq!(sync.sync(&mut p, &n), []);
        // Stored as it was: features read the file's.
        assert_eq!(p.workflow.verify["api"], ["make test"]);
        let n = now(&mut p, &tmp.0);
        sync.mark(&p, &n);
        assert_eq!(sync.news(), Vec::<String>::new());
        let marks: Vec<(&str, Mark, Vec<&String>)> = (sync.marks().iter())
            .map(|m| (m.key.as_str(), m.mark, m.parts.keys().collect()))
            .collect();
        // Only what the user has the file hasn't, to port.
        let web = "web".to_owned();
        assert_eq!(marks, [("workflow.verify", Mark::Changed, vec![&web])]);
    }

    #[test]
    fn a_project_meeting_its_file_takes_what_the_user_hasnt_set() {
        let tmp = home(
            "name = \"app\"\n\n[workflow]\nignore = [\"dist\"]\n\n\
             [workflow.copy]\napi = [\".env\"]\n\n[workflow.verify]\napi = [\"make test\"]\n",
        );
        let mut p = project(&[]);
        p.workflow.ignore = vec!["target".into()];
        let mut sync = SharedSync::default();
        let n = now(&mut p, &tmp.0);
        let effects = sync.sync(&mut p, &n);
        assert_eq!(
            effects,
            [Effect::Notice(
                "Took files to copy from A's shared file".into()
            )]
        );
        assert_eq!(p.workflow.copy["api"], [".env"]);
        assert_eq!(p.workflow.ignore, ["target"]);
        // Not taken: features read it from the file.
        assert!(p.workflow.verify.is_empty());
        let n = now(&mut p, &tmp.0);
        sync.mark(&p, &n);
        let marks: Vec<(&str, Mark)> = (sync.marks().iter())
            .map(|m| (m.key.as_str(), m.mark))
            .collect();
        assert_eq!(
            marks,
            [
                ("before_start", Mark::OnlyYours),
                ("workflow.ignore", Mark::Changed),
            ]
        );
    }

    #[test]
    fn taking_what_the_file_lacks_says_yours_went() {
        let tmp = home("name = \"app\"\n");
        let mut p = project(&[]);
        let mut sync = SharedSync::default();
        let n = now(&mut p, &tmp.0);
        assert_eq!(sync.sync(&mut p, &n), []);
        p.before_start = "make up".into();
        let n = now(&mut p, &tmp.0);
        let effects = sync.take(&mut p, &n, Some("before_start".into()));
        let name = label("before_start", &[None]);
        let said = format!("Removed your {name}: A's shared file has none");
        assert_eq!(effects, [Effect::Notice(said)]);
        assert_eq!(p.before_start, "");
    }

    #[test]
    fn undo_puts_back_a_take_and_a_port_unless_changed_since() {
        let tmp = home("name = \"app\"\n");
        let mut p = project(&[]);
        let mut sync = SharedSync::default();
        let n = now(&mut p, &tmp.0);
        assert_eq!(sync.sync(&mut p, &n), []);
        p.before_start = "make up".into();
        let was = ProjectSettings::of(&p);
        // Remove yours, undone.
        let n = now(&mut p, &tmp.0);
        let undo = Undo::before(&p);
        sync.take(&mut p, &n, Some("before_start".into()));
        let undo = undo.done(&p);
        assert_eq!(
            undo.clone().put_back(&mut p).unwrap(),
            "Your settings are back as they were"
        );
        assert_eq!(ProjectSettings::of(&p), was);
        // A port, undone: the file too.
        let file = std::fs::read_to_string(tmp.0.join(FILE)).unwrap();
        let n = now(&mut p, &tmp.0);
        let (_, _, undo) = port(&mut p, &n, "before_start").unwrap();
        assert_ne!(std::fs::read_to_string(tmp.0.join(FILE)).unwrap(), file);
        let mut q = p.clone();
        q.after_stop = "make down".into();
        assert!(
            undo.clone().put_back(&mut q).is_err(),
            "settings changed since"
        );
        undo.put_back(&mut p).unwrap();
        assert_eq!(std::fs::read_to_string(tmp.0.join(FILE)).unwrap(), file);
        assert_eq!(ProjectSettings::of(&p), was);
    }

    #[test]
    fn a_ported_change_stays_when_the_team_changes_something_else() {
        let tmp =
            home("name = \"app\"\nbefore_start = \"make db\"\n\n[workflow]\nignore = [\"dist\"]\n");
        let mut p = project(&[]);
        let mut sync = SharedSync::default();
        // It meets its file: the file is its base, the user's are marked.
        let mut workflow = SharedWorkflow::of(&p.workflow);
        workflow.ignore = vec!["dist".into()];
        workflow.apply(&mut p.workflow);
        p.before_start = "make up".into();
        let n = now(&mut p, &tmp.0);
        assert_eq!(sync.sync(&mut p, &n), []);
        let n = now(&mut p, &tmp.0);
        sync.mark(&p, &n);
        let marks: Vec<(&str, Mark)> = (sync.marks().iter())
            .map(|m| (m.key.as_str(), m.mark))
            .collect();
        assert_eq!(marks, [("before_start", Mark::Changed)]);
        // The user ports theirs.
        let n = now(&mut p, &tmp.0);
        port(&mut p, &n, "before_start").unwrap();
        let n = now(&mut p, &tmp.0);
        sync.mark(&p, &n);
        assert_eq!(sync.marks(), []);
        // A pull brings the team's other change: taken, the port kept.
        let text = std::fs::read_to_string(tmp.0.join(FILE)).unwrap();
        let text = ported(&text, "after_stop", Some(&json!("make down"))).unwrap();
        std::fs::write(tmp.0.join(FILE), text).unwrap();
        let n = now(&mut p, &tmp.0);
        let effects = sync.sync(&mut p, &n);
        assert_eq!(
            effects,
            [Effect::Notice(
                "Took stop commands from A's shared file".into()
            )]
        );
        assert_eq!(
            (p.before_start.as_str(), p.after_stop.as_str()),
            ("make up", "make down")
        );
        let n = now(&mut p, &tmp.0);
        sync.mark(&p, &n);
        assert_eq!(sync.marks(), []);
    }

    #[test]
    fn take_leaves_a_side_alone() {
        let tmp = home("name = \"app\"\n\n[[workspace]]\nlabel = \"API\"\ndir = \"api\"\n");
        let api = tmp.0.join("api");
        std::fs::create_dir_all(&api).unwrap();
        let mut p = project(&[&api]);
        p.workspaces[0].side = Some(true);
        p.before_start = String::new();
        let mut base =
            shared::parse("name = \"app\"\n\n[[workspace]]\nlabel = \"api\"\ndir = \"api\"\n")
                .unwrap();
        base.name = "app".into();
        p.shared_base = Some(Box::new(base));
        let mut sync = SharedSync::default();
        let n = now(&mut p, &tmp.0);
        // The team changed it: nothing taken quietly, nothing marked, so
        // neither offered nor told.
        assert_eq!(sync.sync(&mut p, &n), []);
        sync.mark(&p, &n);
        assert_eq!(sync.marks(), []);
        assert_eq!(sync.take(&mut p, &n, None), []);
        // Nor when asked by its key.
        let effects = sync.take(&mut p, &n, Some("workspace api".into()));
        assert_eq!(
            effects,
            [Effect::Error(
                "Couldn't take workspace API from the shared file: it is one of your sides".into()
            )]
        );
    }

    #[test]
    fn another_project_shown_is_told_its_news_again() {
        let mut sync = SharedSync {
            marks: vec![SharedMark {
                key: "before_start".into(),
                label: "start commands".into(),
                mark: Mark::SharedChanged,
                parts: BTreeMap::new(),
                record: None,
                shared: None,
                base: None,
                mine: None,
            }],
            ..Default::default()
        };
        sync.due("a", None);
        assert_eq!(sync.news(), ["start commands"]);
        assert!(sync.news().is_empty());
        sync.due("a", None);
        assert!(sync.news().is_empty());
        sync.due("b", None);
        assert_eq!(sync.news(), ["start commands"]);
    }

    #[test]
    fn an_item_of_yours_the_team_changes_too_is_news() {
        let mark = |mark| SharedMark {
            key: "before_start".into(),
            label: "start commands".into(),
            mark,
            parts: BTreeMap::new(),
            record: None,
            shared: None,
            base: None,
            mine: None,
        };
        let mut sync = SharedSync {
            marks: vec![mark(Mark::Changed)],
            ..Default::default()
        };
        sync.due("a", None);
        assert!(sync.news().is_empty());
        sync.marks = vec![mark(Mark::SharedChanged)];
        assert_eq!(sync.news(), ["start commands"]);
        assert!(sync.news().is_empty());
        // Settled, then put back as it was told (an Undo): no news.
        sync.marks = vec![];
        assert!(sync.news().is_empty());
        sync.marks = vec![mark(Mark::SharedChanged)];
        assert!(sync.news().is_empty());
        // Changed by the team again: news again.
        sync.marks = vec![SharedMark {
            shared: Some(json!("make db")),
            ..mark(Mark::SharedChanged)
        }];
        assert_eq!(sync.news(), ["start commands"]);
    }

    #[test]
    fn items_are_called_as_the_user_knows_them() {
        let ws = json!({"label": "api", "dir": "api"});
        assert_eq!(label("workspace api", &[Some(&ws)]), "workspace api");
        assert_eq!(label("workflow.verify", &[]), "checks");
        assert_eq!(label("before_start", &[]), "start commands");
        assert_eq!(
            workspace_key(Path::new("."), Kind::Terminal),
            "workspace . (terminal)"
        );
    }
}
