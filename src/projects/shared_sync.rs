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

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

use serde_json::Value;

use super::{
    Kind, Project, WorkspaceRecord,
    shared::{self, FILE, Shared, SharedTab, SharedWorkflow, SharedWorkspace},
};
use crate::ui::{menu::MenuAction, toast::Level};

/// An item's value in each of the three, by its key.
pub type Items = BTreeMap<String, Value>;

/// The key of a workflow key's item: `workflow.verify`.
const WORKFLOW: &str = "workflow.";
/// The key of a workspace's item: `workspace api`, by its folder.
const WORKSPACE: &str = "workspace ";

/// How long a project shows before its shared file is set against it:
/// till then its workspaces are still coming back.
const SHOWN_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// The key of the workspace on `dir`, relative to the home, of `kind`.
fn workspace_key(dir: &Path, kind: Kind) -> String {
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
        key => key.strip_prefix(WORKFLOW).unwrap_or(key).to_owned(),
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
fn preview(key: &str, shared: Option<&Value>, mine: Option<&Value>) -> String {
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
    /// The user's workspace it is, for a workspace's item.
    pub record: Option<String>,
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
            mine: shared::mine(project, &home, agents),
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
        let body = preview(key, shared.get(key), mine.get(key));
        let body = (!body.is_empty())
            .then(|| format!("{body}\n\nCommit the file for the team to get it."));
        (name, body)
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

/// The shown project's sync with its shared file: its Home, when the file
/// was last set against it, what of it differs, and what the user was
/// told. The shell runs the effects it returns and saves the project.
#[derive(Default)]
pub struct SharedSync {
    /// The shown project's Home, asked again as its workspaces change.
    pub home: super::home::Shown,
    watch: Option<Watch>,
    marks: Vec<SharedMark>,
    /// The items already marked, so a toast tells only new ones.
    told: BTreeSet<String>,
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
    }

    /// Mark again what of `project` differs from its shared file (`now`).
    pub fn mark(&mut self, project: &Project, now: &Now) {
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
                Some(SharedMark {
                    label: label(&key, &[mine.get(&key), shared.get(&key)]),
                    record: records.get(&key).cloned(),
                    key,
                    mark,
                })
            })
            .collect();
    }

    /// The items marked Shared changed not told yet, by label; told from
    /// here.
    pub fn news(&mut self) -> Vec<String> {
        let new = (self.marks.iter())
            .filter(|m| m.mark == Mark::SharedChanged && !self.told.contains(&m.key))
            .map(|m| m.label.clone())
            .collect();
        (self.told).extend(self.marks.iter().map(|m| m.key.clone()));
        new
    }

    /// Take what only the team changed in `project`'s shared file
    /// (`now`), quietly. A project meeting its file for the first time
    /// takes it as its base: what differs from it is the user's.
    pub fn sync(&mut self, project: &mut Project, now: &Now) -> Vec<Effect> {
        let Some(mut base) = now.base.clone() else {
            tracing::info!("project {} takes its shared file as its base", now.id);
            project.shared_base = Some(Box::new(now.shared.clone()));
            return Vec::new();
        };
        let (shared, old, mine) = now.items();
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
        if Some(&base) != now.base.as_ref() {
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
        let (mut effects, mut taken) = (Vec::new(), Vec::new());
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
            taken.push(label(key, &[shared.get(key)]));
        }
        project.shared_base = Some(Box::new(base));
        if !taken.is_empty() {
            let text = format!("Took {} from {}'s shared file", taken.join(", "), now.name);
            effects.push(Effect::Notice(text));
        }
        effects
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

/// Write the user's item `key` of `project` into its shared file (`now`),
/// and make it the base. Gives the file and what the item is called.
pub fn port(project: &mut Project, now: &Now, key: &str) -> Result<(PathBuf, String), String> {
    let mine = items(&now.mine).remove(key);
    let name = label(key, &[mine.as_ref()]);
    let path = now.home.join(FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|err| format!("Couldn't read {}: {err}", path.display()))?;
    let text = ported(&text, key, mine.as_ref())?;
    // What gerdr reads back has to be a shared file still.
    shared::parse(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    std::fs::write(&path, text)
        .map_err(|err| format!("Couldn't write {}: {err}", path.display()))?;
    let mut base = now.base.clone().unwrap_or_else(|| now.shared.clone());
    if let Err(err) = put(&mut base, key, mine) {
        tracing::warn!("{err}");
    }
    project.shared_base = Some(Box::new(base));
    Ok((path, name))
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

impl crate::Gerdr {
    /// The shown project beside its shared file, if it has one; an error
    /// says what in the file is wrong.
    fn shared_now(&mut self) -> Option<Result<Now, String>> {
        let id = self.project.clone()?;
        let home = self.sides_home()?;
        if self.record_tabs() {
            self.projects.save();
        }
        let agents = self.settings.agent_config.clone();
        let read = Now::read(self.projects.project_mut(&id)?, home, &agents)?;
        if read.as_ref().is_ok_and(|(_, pinned)| *pinned) {
            self.projects.save();
        }
        Some(read.map(|(now, _)| now))
    }

    /// Set the shown project against its shared file once it shows, and
    /// again each time the file changes: every `RECORDS_INTERVAL`.
    pub(crate) fn watch_shared_file(&mut self) {
        let Some(id) = self.project.clone() else {
            return;
        };
        let home = self.shown_home();
        let file = (home.as_ref()).and_then(|(home, _)| home.join(FILE).metadata().ok());
        let file = file.filter(|m| m.is_file());
        // A file a pull brought, or took away: the sides change with it.
        if home.is_some_and(|(_, had)| had != file.is_some()) {
            self.forget_sides_home();
            self.prune();
        }
        let stamp = file.and_then(|m| m.modified().ok());
        if self.life.shared.due(&id, stamp) {
            self.sync_shared();
        }
    }

    /// Take what only the team changed in the shown project's shared
    /// file, quietly; mark what both changed, and say so.
    fn sync_shared(&mut self) {
        let now = match self.shared_now() {
            None => return self.life.shared.clear(),
            Some(Err(err)) => {
                tracing::warn!("{err}");
                return self.show_error(err);
            }
            Some(Ok(now)) => now,
        };
        let Some(project) = self.projects.project_mut(&now.id) else {
            return;
        };
        let effects = self.life.shared.sync(project, &now);
        self.projects.save();
        self.run_shared(&now.home, effects);
        self.refresh_shared_marks();
        let new = self.life.shared.news();
        if !new.is_empty() {
            let text = format!(
                "{}'s shared file changed {}, which you changed too: yours kept",
                now.name,
                new.join(", ")
            );
            tracing::info!("{text}");
            let review = ("Review".to_owned(), MenuAction::SharedReview);
            self.toast_with(text, Level::Info, Some(review));
        }
    }

    /// Run what a sync step of the project whose home is `home` returned.
    fn run_shared(&mut self, home: &Path, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Workspace { key, shared, base } => {
                    self.take_workspace(home, &key, shared.map(|s| *s), base.map(|b| *b));
                }
                Effect::Notice(text) => {
                    tracing::info!("{text}");
                    self.show_notice(text);
                }
                Effect::Error(text) => {
                    tracing::warn!("{text}");
                    self.show_error(text);
                }
            }
        }
    }

    /// Mark again what of the shown project differs from its shared file.
    pub(crate) fn refresh_shared_marks(&mut self) {
        let Some(Ok(now)) = self.shared_now() else {
            return self.life.shared.clear();
        };
        if let Some(project) = self.projects.project(&now.id) {
            self.life.shared.mark(project, &now);
        }
    }

    /// The mark of workspace `record` of the shown project, if it has one.
    pub(crate) fn shared_mark(&self, record: &str) -> Option<&SharedMark> {
        self.life.shared.mark_of(record)
    }

    /// Make the shown project's workspace `key` as `shared` says (`base`:
    /// as it said before): opened, closed (asked first if something runs
    /// in it), or its tabs changed. Of its tabs, those the team dropped
    /// close and those it added open; the user's own stay.
    fn take_workspace(
        &mut self,
        home: &Path,
        key: &str,
        shared: Option<SharedWorkspace>,
        base: Option<SharedWorkspace>,
    ) {
        let find = |g: &Self| {
            g.workspaces.iter().position(|ws| {
                g.record(&ws.record)
                    .is_some_and(|r| item_key(r, home).as_deref() == Some(key))
            })
        };
        let Some(shared) = shared else {
            if let Some(w) = find(self) {
                self.close_workspace(w);
            }
            return;
        };
        let Some(w) = find(self) else {
            return self.open_shared_workspace(home.join(&shared.dir), &shared);
        };
        let id = self.workspaces[w].record.clone();
        let Some(record) = self.record(&id).cloned() else {
            return;
        };
        if let Some(r) = (self.project.clone()).and_then(|p| self.projects.record_mut(&p, &id)) {
            r.label = shared.label.clone();
            r.venv = shared.venv.clone();
        }
        if !shared.label.is_empty() {
            self.workspaces[w].name = shared.label.clone();
        }
        let agents = self.settings.agent_config.clone();
        let forms: Vec<Option<SharedTab>> = shared::with_look(&agents, false, |look| {
            (self.workspaces[w].tabs.iter())
                .map(|t| shared::shared_tab(&t.save()?, &record, home, look, &mut Vec::new()))
                .collect()
        });
        let dropped = base.map(|b| b.tabs).unwrap_or_default();
        for (t, form) in forms.iter().enumerate().rev() {
            if form
                .as_ref()
                .is_some_and(|f| dropped.contains(f) && !shared.tabs.contains(f))
            {
                let Some(w) = find(self) else { return };
                // What runs in it stays: the tab is the user's then.
                let tab = &self.workspaces[w].tabs[t];
                if tab.panes.iter().all(|p| self.running_in(p).is_none()) {
                    self.close_tab_in(w, t);
                }
            }
        }
        let Some(w) = find(self) else { return };
        let dir = self.workspaces[w].dir.clone();
        let mut zed = false;
        for tab in &shared.tabs {
            if !forms.iter().flatten().any(|f| f == tab) {
                zed |= self.open_shared_tab(w, &dir, tab, true);
            }
        }
        if zed {
            self.launch_next_zed();
        }
        self.prune();
        self.projects.save();
    }

    /// Take item `key` of the shown project's shared file, or each one
    /// marked Shared changed (`None`), over the user's.
    pub(crate) fn take_shared_item(&mut self, key: Option<String>) {
        let now = match self.shared_now() {
            Some(Ok(now)) => now,
            Some(Err(err)) => {
                tracing::warn!("{err}");
                return self.show_error(err);
            }
            None => return self.show_warning("This project has no shared file now".into()),
        };
        let Some(project) = self.projects.project_mut(&now.id) else {
            return;
        };
        let effects = self.life.shared.take(project, &now, key);
        self.projects.save();
        self.run_shared(&now.home, effects);
        self.refresh_shared_marks();
    }

    /// Ask to write the user's item `key` into the shown project's shared
    /// file, showing what that changes in it.
    pub(crate) fn ask_port_shared(&mut self, key: String) {
        let now = match self.shared_now() {
            Some(Ok(now)) => now,
            Some(Err(err)) => {
                tracing::warn!("{err}");
                return self.show_error(err);
            }
            None => return self.show_warning("This project has no shared file now".into()),
        };
        let (name, body) = now.porting(&key);
        let Some(body) = body else {
            return self.show_notice(format!("The shared file has {name} as you have it"));
        };
        let then = crate::ui::confirm::Then::PortShared {
            project: now.id,
            key,
        };
        self.ask(
            format!("Port {name} to the shared file?"),
            body,
            "Port",
            then,
        );
    }

    /// Write the user's item `key` into project `id`'s shared file, if it
    /// is still the one shown.
    pub(crate) fn port_shared(&mut self, id: &str, key: &str) {
        let now = match self.shared_now() {
            Some(Ok(now)) if now.id == id => now,
            Some(Err(err)) => {
                tracing::warn!("{err}");
                return self.show_error(err);
            }
            _ => return self.show_warning("That project isn't shown now: nothing ported".into()),
        };
        let Some(project) = self.projects.project_mut(&now.id) else {
            return;
        };
        let (path, name) = match port(project, &now, key) {
            Ok(done) => done,
            Err(err) => {
                tracing::warn!("{err}");
                return self.show_error(err);
            }
        };
        self.projects.save();
        self.refresh_shared_marks();
        let file = crate::sys::paths::tilde(&path, crate::home_dir().as_deref());
        let text = format!("Ported {name} to {file}: commit it for the team");
        tracing::info!("{text}");
        let open = ("Open".to_owned(), MenuAction::OpenSharedFile(path));
        self.toast_with(text, Level::Success, Some(open));
    }

    /// The menu of what of the shown project differs from its shared file:
    /// Take shared or Port to shared for each, and the file to open.
    pub(crate) fn open_shared_review(&mut self) {
        use crate::ui::menu::{MenuItem, MenuSpec};
        self.refresh_shared_marks();
        let Some(home) = self.sides_home() else {
            return self.show_warning("This project has no shared file now".into());
        };
        let marks = self.life.shared.marks().to_vec();
        let theirs: Vec<&SharedMark> = marks
            .iter()
            .filter(|m| m.mark == Mark::SharedChanged)
            .collect();
        let yours: Vec<&SharedMark> = marks
            .iter()
            .filter(|m| m.mark != Mark::SharedChanged)
            .collect();
        let mut items = Vec::new();
        if marks.is_empty() {
            items.push(MenuItem::note("Your project is as its shared file says"));
        }
        if !theirs.is_empty() {
            items.push(MenuItem::note("Shared changed, yours kept"));
            for m in &theirs {
                let take = MenuAction::TakeShared(Some(m.key.clone()));
                items.push(MenuItem::new(&format!("Take shared {}", m.label), take));
            }
            if theirs.len() > 1 {
                items.push(MenuItem::new(
                    "Take all shared",
                    MenuAction::TakeShared(None),
                ));
            }
        }
        if !yours.is_empty() {
            items.push(MenuItem::note("Yours, not in the shared file"));
            for m in &yours {
                let port = MenuAction::PortShared(m.key.clone());
                let text = format!("Port {} to shared ({})", m.label, m.mark.word());
                items.push(MenuItem::new(&text, port));
            }
        }
        let missing = self.missing_repo_count();
        if missing > 0 {
            let text = format!("Clone missing repos ({missing})");
            items.push(MenuItem::new(&text, MenuAction::CloneMissing));
        }
        items.push(MenuItem::new(
            "Open the shared file",
            MenuAction::OpenSharedFile(home.join(FILE)),
        ));
        let area = self.content_rect();
        let anchor = smithay::utils::Rectangle::new(
            (area.loc.x + area.size.w / 2, area.loc.y + area.size.h / 3).into(),
            (0, 0).into(),
        );
        self.open_menu(MenuSpec { anchor, items });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    use crate::projects::hooks::tests::{TempDir, project};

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
                record: None,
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
    fn items_are_called_as_the_user_knows_them() {
        let ws = json!({"label": "api", "dir": "api"});
        assert_eq!(label("workspace api", &[Some(&ws)]), "workspace api");
        assert_eq!(label("workflow.verify", &[]), "verify");
        assert_eq!(label("before_start", &[]), "start commands");
        assert_eq!(
            workspace_key(Path::new("."), Kind::Terminal),
            "workspace . (terminal)"
        );
    }
}
