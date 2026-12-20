//! A project's shared file: `.gerdr/project.toml` in its home folder, in
//! git, so a teammate who clones the home gets the project set up as the
//! team means it: its workspaces and their tabs, start and stop commands,
//! ticket repositories and the workflow keys that hold on any machine.
//!
//! It is a starting base, not the project: what gerdr changes stays in the
//! user's own project file (`projects/<id>.json`), and only an explicit
//! Port to shared writes back into it (see ADR 0008). What is one user's
//! own never goes in: agents and their sessions, machines and their
//! folders, sandbox variables, absolute paths, runtime ids.
//!
//! Made from a project with `export`, which writes commands as a person
//! types them: a pane's saved command is its argv (`python
//! /home/me/app/.venv/bin/celery …`), which holds on no other machine.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{
    INTERPRETERS, Kind, Project, Retro, SHELLS, VenvSetting, Workflow, WorkspaceRecord,
    program_name, split_command,
};
use crate::{
    feature::{ShipMode, sandbox_pages::Page},
    inbox::issues::TicketRepo,
    panes::{
        desktop::shell_quote,
        layout::{Dir, SavedLeaf, SavedNode},
    },
};

/// Where the file is, under a project's home folder.
pub const FILE: &str = ".gerdr/project.toml";

/// A tab's leaf that shows the workspace's Zed.
pub const ZED: &str = "zed";
/// A tab's leaf that is a terminal running nothing.
pub const SHELL: &str = "shell";

/// What `.gerdr/project.toml` holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    pub name: String,
    /// Run before the project's session starts (see `Project::before_start`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub before_start: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub after_stop: String,
    /// A home repository with no repositories yet (`layout::find_root`). The
    /// file's alone: only `to_text` writes it, and neither what is set
    /// against the file nor a project's own file has it, as older gerdrs
    /// refuse a key they don't know.
    #[serde(default, skip_serializing)]
    pub home: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tickets: Vec<TicketRepo>,
    #[serde(default, skip_serializing_if = "SharedWorkflow::is_empty")]
    pub workflow: SharedWorkflow,
    /// The repositories under the home, to clone where missing.
    #[serde(default, rename = "repo", skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<Repo>,
    #[serde(default, rename = "workspace", skip_serializing_if = "Vec::is_empty")]
    pub workspaces: Vec<SharedWorkspace>,
}

/// A repository under the home folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repo {
    /// Relative to the home folder.
    pub folder: PathBuf,
    pub url: String,
}

/// A workspace as the team opens it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedWorkspace {
    pub label: String,
    /// Relative to the home folder; `.` for the home itself.
    pub dir: PathBuf,
    #[serde(default = "project_kind")]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "is_auto")]
    pub venv: VenvSetting,
    #[serde(default, rename = "tab", skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<SharedTab>,
}

/// A tab: rows one under the other, each of leaves side by side. A leaf is
/// `zed`, `shell`, a page (`https://…`), or a command a terminal runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedTab {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub rows: Vec<Vec<String>>,
}

/// The workflow keys that hold on any machine (see `Workflow` for each).
/// Not here, each user's own: `agents`, `skills`, `machines`,
/// `machine_folders`, `sandbox_env`, `allow_same_reviewer`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedWorkflow {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub base: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ship: Option<ShipMode>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub setup: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cleanup: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub copy: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verify: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_timeout: Option<u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub run: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prepare: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sandbox_outside: Vec<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sandbox_pages: Vec<Page>,
    #[serde(default, skip_serializing_if = "Retro::is_offer")]
    pub retro: Retro,
}

fn project_kind() -> Kind {
    Kind::Project
}

fn is_auto(venv: &VenvSetting) -> bool {
    *venv == VenvSetting::Auto
}

impl SharedWorkflow {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The shared keys of `w`, as they are.
    pub fn of(w: &Workflow) -> Self {
        SharedWorkflow {
            ignore: w.ignore.clone(),
            base: w.base.clone(),
            ship: w.ship,
            setup: w.setup.clone(),
            cleanup: w.cleanup.clone(),
            copy: w.copy.clone(),
            verify: w.verify.clone(),
            verify_timeout: w.verify_timeout,
            run: w.run.clone(),
            prepare: w.prepare.clone(),
            sandbox_outside: w.sandbox_outside.clone(),
            sandbox_url: w.sandbox_url.clone(),
            sandbox_pages: w.sandbox_pages.clone(),
            retro: w.retro,
        }
    }

    /// Set its keys in `w`, leaving the user's own there.
    pub fn apply(&self, w: &mut Workflow) {
        let s = self.clone();
        w.ignore = s.ignore;
        w.base = s.base;
        w.ship = s.ship;
        w.setup = s.setup;
        w.cleanup = s.cleanup;
        w.copy = s.copy;
        w.verify = s.verify;
        w.verify_timeout = s.verify_timeout;
        w.run = s.run;
        w.prepare = s.prepare;
        w.sandbox_outside = s.sandbox_outside;
        w.sandbox_url = s.sandbox_url;
        w.sandbox_pages = s.sandbox_pages;
        w.retro = s.retro;
    }
}

/// The workflow keys a feature reads from the shared file in its own
/// folder each time it runs them, over its project's (ADR 0030): what
/// features run on their own, and how long a check may run.
pub const LIVE: [&str; 5] = [
    "workflow.setup",
    "workflow.verify",
    "workflow.cleanup",
    "workflow.prepare",
    "workflow.verify_timeout",
];

impl SharedWorkflow {
    /// Set its `LIVE` keys over `w`'s: a repository's list where it has
    /// one, the time limit where it sets one. A repository it doesn't name
    /// keeps the project's list.
    pub fn over(&self, w: &mut Workflow) {
        w.setup.extend(self.setup.clone());
        w.verify.extend(self.verify.clone());
        w.cleanup.extend(self.cleanup.clone());
        w.prepare.extend(self.prepare.clone());
        if self.verify_timeout.is_some() {
            w.verify_timeout = self.verify_timeout;
        }
    }
}

/// The workflow of the shared file in folder `dir`, as `read` gives it,
/// read again only once the file changed: features read it each time they
/// run, and their pages each time they show.
pub fn workflow_in(dir: &Path) -> Result<Option<SharedWorkflow>, String> {
    use std::{
        collections::HashMap,
        sync::{LazyLock, Mutex},
        time::SystemTime,
    };
    type Seen = (
        Option<SystemTime>,
        u64,
        Result<Option<SharedWorkflow>, String>,
    );
    static READ: LazyLock<Mutex<HashMap<PathBuf, Seen>>> = LazyLock::new(Default::default);
    let path = dir.join(FILE);
    let Ok(meta) = std::fs::metadata(&path) else {
        if let Ok(mut read) = READ.lock() {
            read.remove(&path);
        }
        return read(dir).map(|s| s.map(|s| s.workflow));
    };
    let stamp = (meta.modified().ok(), meta.len());
    let read_now = || read(dir).map(|s| s.map(|s| s.workflow));
    let Ok(mut cache) = READ.lock() else {
        return read_now();
    };
    if let Some((at, len, out)) = cache.get(&path)
        && (*at, *len) == stamp
    {
        return out.clone();
    }
    let out = read_now();
    cache.insert(path, (stamp.0, stamp.1, out.clone()));
    out
}

/// The shared file in the home folder `home`: `None` without one; an error
/// names the file and what in it is wrong.
pub fn read(home: &Path) -> Result<Option<Shared>, String> {
    let path = home.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("Couldn't read {}: {err}", path.display())),
    };
    parse(&text)
        .map(Some)
        .map_err(|err| format!("{}: {err}", path.display()))
}

/// A shared file out of `text`.
pub fn parse(text: &str) -> Result<Shared, String> {
    toml::from_str(text).map_err(|err| err.message().to_owned())
}

/// What the file says first, for whoever opens it.
const HEADER: &str = "\
# This project's gerdr setup, shared through git: a teammate's gerdr starts
# the project from it. Each user's own changes stay in their gerdr; edit this
# file, or use Port to shared, to change it for everyone.

";

/// `shared` as the file holds it.
pub fn to_text(shared: &Shared) -> Result<String, String> {
    let body = toml::to_string_pretty(shared).map_err(|err| err.to_string())?;
    let mut doc: toml_edit::DocumentMut = body.parse().map_err(|err| format!("{err}"))?;
    if shared.home && shared.repos.is_empty() {
        doc.insert("home", toml_edit::value(true));
    }
    // A tab's rows read as a grid: a row a line.
    let tabs = (doc
        .get_mut("workspace")
        .and_then(|w| w.as_array_of_tables_mut()))
    .into_iter()
    .flat_map(|w| w.iter_mut())
    .filter_map(|ws| ws.get_mut("tab")?.as_array_of_tables_mut());
    for tab in tabs.flat_map(|t| t.iter_mut()) {
        let Some(rows) = tab.get_mut("rows").and_then(|r| r.as_array_mut()) else {
            continue;
        };
        for row in rows.iter_mut() {
            if let Some(row) = row.as_array_mut() {
                row.fmt();
            }
            row.decor_mut().set_prefix("\n    ");
        }
        rows.set_trailing_comma(true);
        rows.set_trailing("\n");
    }
    Ok(format!("{HEADER}{doc}"))
}

/// What `export` made, and what of the project it left out, a line each.
#[derive(Debug, Default)]
pub struct Export {
    pub shared: Shared,
    pub left_out: Vec<String>,
}

/// What `export` asks of the machine.
pub struct Look<'a> {
    /// Whether the saved command runs an agent CLI.
    pub agent: &'a dyn Fn(&str) -> bool,
    /// The program called `name` that PATH finds.
    pub on_path: &'a dyn Fn(&str) -> Option<PathBuf>,
    /// Whether a folder is a repository's own (holds `.git`).
    pub repo: &'a dyn Fn(&Path) -> bool,
    /// The `origin` URL of the repository at a folder.
    pub origin: &'a dyn Fn(&Path) -> Option<String>,
    /// Whether the file is executable.
    pub executable: &'a dyn Fn(&Path) -> bool,
}

/// A shared file for `project`, whose home folder is `home`: its workspaces
/// in the home but for features', with what of them holds elsewhere.
pub fn export(project: &Project, home: &Path, look: &Look) -> Export {
    let mut out = Export::default();
    out.shared.name = project.name.clone();
    out.shared.before_start = project.before_start.clone();
    out.shared.after_stop = project.after_stop.clone();
    out.shared.tickets = project.tickets.clone();
    out.shared.workflow = SharedWorkflow::of(&project.workflow);
    for (repo, lines) in &mut out.shared.workflow.run {
        let dir = home.join(repo);
        // A line with no path of this machine is kept as the user wrote it,
        // so it reads the same as the file's.
        let local = |line: &str| {
            split_command(line)
                .iter()
                .any(|w| Path::new(w).is_absolute())
        };
        lines.retain_mut(|line| match typed(line, &dir, home, look) {
            _ if !local(line) => true,
            Ok(typed) => {
                *line = typed;
                true
            }
            Err(why) => {
                out.left_out.push(format!("workflow run of {repo}: {why}"));
                false
            }
        });
    }
    for ws in &project.workspaces {
        let name = if ws.label.is_empty() {
            ws.dir.display().to_string()
        } else {
            ws.label.clone()
        };
        let rel = match item_dir(ws, home) {
            Ok(rel) => rel,
            Err(why) => {
                out.left_out.push(format!("{name}: {why}"));
                continue;
            }
        };
        if rel != Path::new(".")
            && (look.repo)(&ws.dir)
            && !out.shared.repos.iter().any(|r| r.folder == rel)
        {
            match (look.origin)(&ws.dir) {
                Some(url) => out.shared.repos.push(Repo {
                    folder: rel.clone(),
                    url,
                }),
                None => out
                    .left_out
                    .push(format!("{name}: its repository has no origin")),
            }
        }
        let venv = match &ws.venv {
            VenvSetting::Path(path) => match relative(path, &ws.dir) {
                Some(rel) => VenvSetting::Path(rel),
                None => {
                    out.left_out
                        .push(format!("{name}: its venv {}", path.display()));
                    VenvSetting::Auto
                }
            },
            venv => venv.clone(),
        };
        let tabs = (ws.tabs.iter())
            .filter_map(|tab| shared_tab(tab, ws, home, look, &mut out.left_out))
            .collect();
        out.shared.workspaces.push(SharedWorkspace {
            label: ws.label.clone(),
            dir: rel,
            kind: ws.kind,
            venv,
            tabs,
        });
    }
    out
}

/// Tab `tab` of workspace `ws` as the shared file holds it; `None` for a
/// page of gerdr's or a tab with nothing shared in it.
pub(crate) fn shared_tab(
    tab: &super::TabRecord,
    ws: &WorkspaceRecord,
    home: &Path,
    look: &Look,
    left_out: &mut Vec<String>,
) -> Option<SharedTab> {
    if tab.doc.is_some() {
        return None;
    }
    let name = if ws.label.is_empty() {
        ws.dir.display().to_string()
    } else {
        ws.label.clone()
    };
    let rows = rows_of(&tab.layout, ws, home, look, &name, left_out)?;
    let rows = rows
        .into_iter()
        .map(|row| row.into_iter().map(|(leaf, _)| leaf).collect());
    Some(SharedTab {
        label: tab.label.clone(),
        rows: rows.collect(),
    })
}

/// Pin to the file's leaves the herdr panes of `ws`'s tabs that are one
/// of `shared`'s tabs as they stand: from then on each is its leaf in the
/// file, whatever runs in it (see `PaneRecord::shared`). Whether any pin
/// changed.
pub(crate) fn pin(
    ws: &mut WorkspaceRecord,
    shared: &SharedWorkspace,
    home: &Path,
    look: &Look,
) -> bool {
    let mut pins = Vec::new();
    let mut free: Vec<&SharedTab> = shared.tabs.iter().collect();
    for tab in ws.tabs.iter().filter(|t| t.doc.is_none()) {
        let Some(rows) = rows_of(&tab.layout, ws, home, look, "", &mut Vec::new()) else {
            continue;
        };
        let form: Vec<Vec<&str>> = (rows.iter())
            .map(|row| row.iter().map(|(leaf, _)| leaf.as_str()).collect())
            .collect();
        let Some(at) = free.iter().position(|t| t.rows == form) else {
            continue;
        };
        free.remove(at);
        let leaves = rows.into_iter().flatten();
        pins.extend(leaves.filter_map(|(leaf, pane)| Some((pane?, leaf))));
    }
    let mut changed = false;
    for (pane, leaf) in pins {
        let record = match ws.panes.iter_mut().find(|p| p.pane_id == pane) {
            Some(record) => record,
            None => {
                ws.panes.push(super::PaneRecord {
                    pane_id: pane,
                    ..Default::default()
                });
                ws.panes.last_mut().expect("just pushed")
            }
        };
        if record.shared.as_ref() != Some(&leaf) {
            record.shared = Some(leaf);
            changed = true;
        }
    }
    changed
}

/// `path` relative to `base`, when it is under it (`.` for `base` itself).
pub(crate) fn relative(path: &Path, base: &Path) -> Option<PathBuf> {
    let rel = path.strip_prefix(base).ok()?;
    Some(if rel.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        rel.to_path_buf()
    })
}

/// The rows of a saved tab: its down splits one under the other, the rest
/// of each side by side; `None` when nothing in it is shared (a tab of
/// agents, say).
/// A leaf of a tab, with its herdr pane for a terminal.
type PaneLeaf = (String, Option<String>);

/// Each leaf comes with its herdr pane, for a terminal.
fn rows_of(
    layout: &SavedNode,
    ws: &WorkspaceRecord,
    home: &Path,
    look: &Look,
    name: &str,
    left_out: &mut Vec<String>,
) -> Option<Vec<Vec<PaneLeaf>>> {
    let mut rows = Vec::new();
    let mut shared = false;
    for row in split_rows(layout) {
        let leaves: Vec<PaneLeaf> = row
            .into_iter()
            .filter_map(|leaf| {
                let said = leaf_of(leaf, ws, home, look, name, left_out)?;
                shared |= said.1;
                let pane = match leaf {
                    SavedLeaf::Herdr { pane_id, .. } => Some(pane_id.clone()),
                    _ => None,
                };
                Some((said.0, pane))
            })
            .collect();
        if !leaves.is_empty() {
            rows.push(leaves);
        }
    }
    (shared && !rows.is_empty()).then_some(rows)
}

/// The leaves of `node` in rows: a down split stacks its sides' rows; any
/// other split puts all its leaves in one row.
fn split_rows(node: &SavedNode) -> Vec<Vec<&SavedLeaf>> {
    match node {
        SavedNode::Split {
            dir: Dir::Down,
            first,
            second,
            ..
        } => {
            let mut rows = split_rows(first);
            rows.extend(split_rows(second));
            rows
        }
        _ => vec![leaves(node)],
    }
}

fn leaves(node: &SavedNode) -> Vec<&SavedLeaf> {
    match node {
        SavedNode::Leaf(leaf) => vec![leaf],
        SavedNode::Split { first, second, .. } => {
            let mut all = leaves(first);
            all.extend(leaves(second));
            all
        }
    }
}

/// A leaf as the file writes it, and whether it is worth a tab of its own
/// (a bare shell left for an agent isn't); `None` to leave it out.
fn leaf_of(
    leaf: &SavedLeaf,
    ws: &WorkspaceRecord,
    home: &Path,
    look: &Look,
    name: &str,
    left_out: &mut Vec<String>,
) -> Option<(String, bool)> {
    match leaf {
        SavedLeaf::Zed => Some((ZED.into(), true)),
        // Zed saved as an app: one that hadn't shown its window yet.
        SavedLeaf::App { command }
            if split_command(command)
                .first()
                .is_some_and(|p| program_name(p) == ZED) =>
        {
            Some((ZED.into(), true))
        }
        SavedLeaf::App { command }
            if command.starts_with("https://") || command.starts_with("http://") =>
        {
            Some((command.clone(), true))
        }
        SavedLeaf::App { command } | SavedLeaf::Window { command, .. } => {
            left_out.push(format!("{name}: the app {command}"));
            None
        }
        SavedLeaf::Herdr { pane_id, .. } => {
            let record = ws.panes.iter().find(|p| &p.pane_id == pane_id);
            // Started from the file, or matched to it: its leaf there.
            if let Some(leaf) = record.and_then(|p| p.shared.as_ref()) {
                return Some((leaf.clone(), true));
            }
            let command = record
                .and_then(|p| p.command.as_deref())
                .filter(|c| !c.trim().is_empty());
            let Some(command) = command else {
                return Some((SHELL.into(), true));
            };
            if (look.agent)(command) {
                left_out.push(format!("{name}: an agent ({})", short(command)));
                return Some((SHELL.into(), false));
            }
            match typed(command, &ws.dir, home, look) {
                Ok(typed) => Some((typed, true)),
                Err(why) => {
                    left_out.push(format!("{name}: {why}"));
                    Some((SHELL.into(), false))
                }
            }
        }
    }
}

/// The first words of `command`, for a line saying what was left out.
fn short(command: &str) -> String {
    let words = split_command(command);
    let program = words.first().map_or("", |w| program_name(w));
    program.to_owned()
}

/// `command`, saved as its argv in `dir`, as a person types it there: the
/// interpreter of an executable script dropped, a program PATH or the
/// workspace's venv finds by its name only, paths under `home` relative to
/// `dir`. An error says what holds only on this machine.
pub fn typed(command: &str, dir: &Path, home: &Path, look: &Look) -> Result<String, String> {
    let mut words = split_command(command);
    if words.is_empty() {
        return Err("an empty command".into());
    }
    let first = program_name(&words[0]);
    let runs_script = SHELLS.contains(&first) || INTERPRETERS.contains(&first);
    if runs_script
        && words.len() > 1
        && !words[1].starts_with('-')
        && (look.executable)(&dir.join(&words[1]))
    {
        words.remove(0);
    }
    let dropped = words.len() < split_command(command).len();
    let mut changed = dropped;
    let mut out = Vec::with_capacity(words.len());
    for (i, word) in words.iter().enumerate() {
        let path = Path::new(word);
        if !path.is_absolute() {
            out.push(word.clone());
            continue;
        }
        let base = program_name(word);
        let in_venv = ["/.venv/bin/", "/venv/bin/"]
            .iter()
            .any(|venv| path.starts_with(dir) && word.contains(venv));
        let found = (look.on_path)(base).is_some_and(|p| same_file(&p, path));
        changed = true;
        if i == 0 && (in_venv || found) {
            out.push(base.to_owned());
        } else if let Some(rel) = relative_to(path, dir, home) {
            out.push(rel);
        } else if i == 0 && runs_script {
            // An interpreter of its own (`/usr/bin/python3`): by its name.
            out.push(base.to_owned());
        } else {
            return Err(format!("{} holds only here", word));
        }
    }
    // shortcut: rebuilt from words, a changed line loses shell syntax (`&&`,
    // `$X`) — saved argv has none; a hand-written `run` line with an absolute
    // path and syntax would need a real shell parser.
    if !changed {
        return Ok(command.to_owned());
    }
    Ok(out
        .iter()
        .map(|w| shell_quote(w))
        .collect::<Vec<_>>()
        .join(" "))
}

/// `path`, under `home`, relative to `dir` (`./x` or `../x`).
fn relative_to(path: &Path, dir: &Path, home: &Path) -> Option<String> {
    path.strip_prefix(home).ok()?;
    let from: Vec<Component> = dir.components().collect();
    let to: Vec<Component> = path.components().collect();
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut rel = PathBuf::new();
    for _ in same..from.len() {
        rel.push("..");
    }
    rel.extend(&to[same..]);
    let rel = rel.to_string_lossy().into_owned();
    Some(if rel.starts_with("..") {
        rel
    } else {
        format!("./{rel}")
    })
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!((crate::sys::fs::canonical(a), crate::sys::fs::canonical(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether workspace `ws` is a side: as the user moved it, else whether
/// it is the Cursor app or its folder is outside `home`, the project's
/// home when that holds a shared file (`Gerdr::sides_home`).
pub fn is_side(ws: &WorkspaceRecord, home: Option<&Path>) -> bool {
    let beside = |home: &Path| ws.kind == Kind::Cursor || !ws.dir.starts_with(home);
    (ws.side).unwrap_or_else(|| home.is_some_and(beside))
}

/// The folder of workspace `ws` relative to `home` when it is an item of
/// the shared file; else why not. The one rule for export, marks and Take:
/// sides, folders outside the home, features' and the Cursor app aren't.
pub fn item_dir(ws: &WorkspaceRecord, home: &Path) -> Result<PathBuf, &'static str> {
    if is_side(ws, Some(home)) {
        return Err("a side");
    }
    let rel = relative(&ws.dir, home).ok_or("outside the home folder")?;
    if ws
        .dir
        .starts_with(home.join(crate::feature::layout::FEATURES_DIR))
    {
        return Err("a feature's");
    }
    if ws.kind == Kind::Cursor {
        return Err("the Cursor app");
    }
    Ok(rel)
}

/// What writing a shared file did: the file, and how many things of the
/// project it left out.
struct Written {
    path: PathBuf,
    left_out: usize,
}

/// Write `project`'s shared file in its home, never over one there, for
/// a client with no window: off any event loop, as it asks git.
/// The file and how many things it left out (see `press::wrote`). The
/// client asked `press::share` first.
pub(crate) fn share(
    project: &Project,
    agents: &BTreeMap<String, String>,
) -> Result<(PathBuf, usize), String> {
    let Some(home) = super::home::of(project) else {
        return Err(format!("{} has no workspace to share", project.name));
    };
    write_export(project, &home, agents).map(|w| (w.path, w.left_out))
}

/// Write `project`'s shared file in `home`, never over one there: off the
/// event loop, as it asks git each repository's origin.
fn write_export(
    project: &Project,
    home: &Path,
    agents: &BTreeMap<String, String>,
) -> Result<Written, String> {
    use std::io::Write;
    let (text, left_out) = export_text(project, home, agents)?;
    let path = home.join(FILE);
    let failed = |err: std::io::Error| format!("Couldn't write {}: {err}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(failed)?;
    file.write_all(text.as_bytes()).map_err(failed)?;
    Ok(Written {
        path,
        left_out,
    })
}

/// Run `f` with this machine's `Look`; without `git`, no repository is
/// one, so git isn't asked (as `mine` needs only workspaces' tabs).
pub(crate) fn with_look<R>(
    agents: &BTreeMap<String, String>,
    git: bool,
    f: impl FnOnce(&Look) -> R,
) -> R {
    let executable = |path: &Path| {
        (path.metadata()).is_ok_and(|m| m.is_file() && crate::sys::fs::is_executable(&m))
    };
    let on_path = |name: &str| {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|dir| dir.join(name))
            .find(|path| executable(path))
    };
    let origin = |dir: &Path| {
        crate::git::runner::run(
            dir,
            &["remote", "get-url", "origin"],
            crate::git::runner::Reach::Read,
        )
        .inspect_err(|err| tracing::warn!("origin of {}: {err}", dir.display()))
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
    };
    let look = Look {
        agent: &|command| crate::agents::cli::runs_agent(command, agents),
        on_path: &on_path,
        repo: &|dir| git && dir.join(".git").exists(),
        origin: &origin,
        executable: &executable,
    };
    f(&look)
}

/// What of `project` its shared file in `home` would hold, as it stands
/// now: to set against the file (see `shared_sync`). Its repositories
/// aren't asked for.
pub fn mine(project: &Project, home: &Path, agents: &BTreeMap<String, String>) -> Shared {
    with_look(agents, false, |look| export(project, home, look).shared)
}

/// `project`'s shared file as written in `home`, what it left out listed
/// at its end, and how many that is.
pub(super) fn export_text(
    project: &Project,
    home: &Path,
    agents: &BTreeMap<String, String>,
) -> Result<(String, usize), String> {
    let out = with_look(agents, true, |look| export(project, home, look));
    let mut text = to_text(&out.shared)?;
    if !out.left_out.is_empty() {
        text.push_str("\n# Left out, as it holds only for whoever wrote this file:\n");
        for line in &out.left_out {
            text.push_str(&format!("# - {line}\n"));
        }
    }
    Ok((text, out.left_out.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::{PaneRecord, TabRecord};

    fn look<'a>(
        agent: &'a dyn Fn(&str) -> bool,
        on_path: &'a dyn Fn(&str) -> Option<PathBuf>,
    ) -> Look<'a> {
        Look {
            agent,
            on_path,
            repo: &|dir| dir.ends_with("api"),
            origin: &|dir| Some(format!("git@host:o/{}.git", dir.file_name()?.to_str()?)),
            executable: &|path| !path.ends_with("plain.sh"),
        }
    }

    const HOME: &str = "/w/app";

    #[test]
    fn a_pinned_pane_is_its_leaf_whatever_runs_in_it() {
        let l = look(&|_| false, &|_| None);
        let home = Path::new(HOME);
        let tab = split(Dir::Right, leaf("a:1"), leaf("a:2"));
        let mut api = ws(
            "api",
            "/w/app/api",
            Kind::Project,
            vec![tab],
            vec![pane("a:1", "/bin/bash ./runlocal.sh")],
        );
        let shared = SharedWorkspace {
            label: "api".into(),
            dir: "api".into(),
            kind: Kind::Project,
            venv: VenvSetting::Auto,
            tabs: vec![SharedTab {
                label: None,
                rows: vec![vec!["./runlocal.sh".into(), SHELL.into()]],
            }],
        };
        let rows = |api: &WorkspaceRecord| {
            shared_tab(&api.tabs[0], api, home, &l, &mut Vec::new())
                .unwrap()
                .rows
        };
        assert!(pin(&mut api, &shared, home, &l));
        assert!(!pin(&mut api, &shared, home, &l), "pinned already");
        // The script exec'd, and the shell ran something: still the file's.
        api.panes[0].command = Some("sleep 100000".into());
        api.panes[1].command = Some("ls".into());
        assert_eq!(rows(&api), shared.tabs[0].rows);
        // A tab that isn't the file's isn't pinned.
        let mut web = ws(
            "web",
            "/w/app/web",
            Kind::Project,
            vec![*leaf("w:1")],
            vec![pane("w:1", "make")],
        );
        assert!(!pin(&mut web, &shared, home, &l));
    }

    // Written with Unix paths.
    #[cfg(unix)]
    #[test]
    fn commands_come_back_as_typed() {
        let on_path = |name: &str| (name == "eb").then(|| PathBuf::from("/u/.local/bin/eb"));
        let l = look(&|_| false, &on_path);
        let dir = Path::new("/w/app/api");
        let home = Path::new(HOME);
        let t = |c: &str| typed(c, dir, home, &l);
        assert_eq!(t("/bin/bash ./runlocal.sh").as_deref(), Ok("./runlocal.sh"));
        // Not executable: the shell stays, by its name.
        assert_eq!(t("/bin/bash ./plain.sh").as_deref(), Ok("bash ./plain.sh"));
        assert_eq!(
            t("/w/app/api/.venv/bin/python /w/app/api/.venv/bin/celery -A api worker -l INFO")
                .as_deref(),
            Ok("celery -A api worker -l INFO")
        );
        assert_eq!(
            t("/u/tools/eb/bin/python /u/.local/bin/eb ssh prod").as_deref(),
            Ok("eb ssh prod")
        );
        assert_eq!(
            t("npx nx run app:serve").as_deref(),
            Ok("npx nx run app:serve")
        );
        assert_eq!(
            t("/w/app/web/node_modules/.bin/vite --config /w/app/api/x.json").as_deref(),
            Ok("../web/node_modules/.bin/vite --config ./x.json")
        );
        // Nothing to change: as written, its shell syntax kept.
        assert_eq!(t("cd x && make $T").as_deref(), Ok("cd x && make $T"));
        let err = t("/opt/odd/tool --flag").unwrap_err();
        assert!(err.contains("/opt/odd/tool"), "{err}");
    }

    fn pane(id: &str, command: &str) -> PaneRecord {
        PaneRecord {
            pane_id: id.into(),
            command: (!command.is_empty()).then(|| command.into()),
            ..Default::default()
        }
    }

    fn leaf(id: &str) -> Box<SavedNode> {
        Box::new(SavedNode::Leaf(SavedLeaf::Herdr {
            pane_id: id.into(),
            chat: false,
        }))
    }

    fn split(dir: Dir, first: Box<SavedNode>, second: Box<SavedNode>) -> SavedNode {
        SavedNode::Split {
            dir,
            ratio: 0.5,
            first,
            second,
        }
    }

    fn ws(
        id: &str,
        dir: &str,
        kind: Kind,
        tabs: Vec<SavedNode>,
        panes: Vec<PaneRecord>,
    ) -> WorkspaceRecord {
        WorkspaceRecord {
            id: id.into(),
            herdr_id: None,
            label: id.into(),
            kind,
            dir: dir.into(),
            venv: VenvSetting::Auto,
            tabs: tabs
                .into_iter()
                .map(|layout| TabRecord {
                    herdr_tab: None,
                    layout,
                    label: None,
                    doc: None,
                })
                .collect(),
            panes,
            folded: Some(true),
            side: None,
            restart_choices: Vec::new(),
            unopened: false,
            checks_open: false,
        }
    }

    fn project() -> Project {
        let zed = Box::new(SavedNode::Leaf(SavedLeaf::App {
            command: "/u/.local/zed.app/bin/zed -n /w/app/api".into(),
        }));
        let api = ws(
            "api",
            "/w/app/api",
            Kind::Project,
            vec![
                split(
                    Dir::Down,
                    zed,
                    Box::new(split(Dir::Right, leaf("a:1"), leaf("a:2"))),
                ),
                split(Dir::Down, leaf("a:3"), leaf("a:4")),
                SavedNode::Leaf(SavedLeaf::App {
                    command: "https://github.com/o/api/actions".into(),
                }),
                SavedNode::Leaf(SavedLeaf::Herdr {
                    pane_id: "a:5".into(),
                    chat: true,
                }),
            ],
            vec![
                pane("a:1", "/bin/bash ./runlocal.sh"),
                pane("a:2", ""),
                pane(
                    "a:3",
                    "/w/app/api/.venv/bin/python /w/app/api/.venv/bin/celery beat",
                ),
                pane("a:4", "/opt/odd/tool"),
                pane("a:5", "claude --resume 123"),
            ],
        );
        let side = ws(
            "gerdr",
            "/u/gerdr",
            Kind::Project,
            vec![SavedNode::Leaf(SavedLeaf::Zed)],
            vec![],
        );
        let feature = ws(
            "f",
            "/w/app/.features/x",
            Kind::Terminal,
            vec![*leaf("f:1")],
            vec![pane("f:1", "make")],
        );
        let root = ws(
            "app",
            "/w/app",
            Kind::Project,
            vec![SavedNode::Leaf(SavedLeaf::Zed)],
            vec![],
        );
        Project {
            id: "app".into(),
            name: "App".into(),
            session: "gerdr-app".into(),
            created: 1,
            last_used: 2,
            state: Default::default(),
            workspaces: vec![side, api, feature, root],
            before_start: "docker compose up -d".into(),
            after_stop: String::new(),
            tickets: Vec::new(),
            workflow: Workflow {
                verify: BTreeMap::from([("api".into(), vec!["make test".into()])]),
                agents: BTreeMap::from([(crate::feature::Stage::Build, "claude".into())]),
                sandbox_env: BTreeMap::from([("KEY".into(), "secret".into())]),
                run: BTreeMap::from([(
                    "api".into(),
                    vec![
                        "/bin/bash ./runlocal.sh".into(),
                        "/w/app/api/.venv/bin/python /w/app/api/.venv/bin/celery beat".into(),
                        "sh scripts/serve.sh local".into(),
                    ],
                )]),
                ..Default::default()
            },
            shared_base: None,
        }
    }

    // Written with Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_project_exports_only_what_holds_for_the_team() {
        let agent = |c: &str| c.starts_with("claude");
        let l = look(&agent, &|_| None);
        let out = export(&project(), Path::new(HOME), &l);
        let s = &out.shared;
        assert_eq!(s.name, "App");
        assert_eq!(s.before_start, "docker compose up -d");
        assert_eq!(s.workflow.verify["api"], vec!["make test"]);
        assert_eq!(
            s.workflow.run["api"],
            vec!["./runlocal.sh", "celery beat", "sh scripts/serve.sh local"]
        );
        assert_eq!(
            s.workspaces
                .iter()
                .map(|w| w.label.as_str())
                .collect::<Vec<_>>(),
            ["api", "app"]
        );
        let api = &s.workspaces[0];
        assert_eq!(api.dir, Path::new("api"));
        assert_eq!(s.workspaces[1].dir, Path::new("."));
        let rows: Vec<&Vec<Vec<String>>> = api.tabs.iter().map(|t| &t.rows).collect();
        assert_eq!(
            rows,
            [
                &vec![
                    vec!["zed".to_owned()],
                    vec!["./runlocal.sh".into(), "shell".into()]
                ],
                &vec![vec!["celery beat".to_owned()], vec!["shell".into()]],
                &vec![vec!["https://github.com/o/api/actions".to_owned()]],
            ],
            "the agent's tab is gone, the odd tool is a shell"
        );
        assert_eq!(
            s.repos,
            [Repo {
                folder: "api".into(),
                url: "git@host:o/api.git".into()
            }],
            "only folders with a .git are repos"
        );
        let said = out.left_out.join("\n");
        for part in [
            "gerdr: a side",
            "f: a feature's",
            "an agent (claude)",
            "/opt/odd/tool",
        ] {
            assert!(said.contains(part), "{part} in {said}");
        }
        let text = to_text(s).unwrap();
        for own in [
            "agents",
            "sandbox_env",
            "secret",
            "folded",
            "herdr",
            "resume",
        ] {
            assert!(!text.contains(own), "{own} in\n{text}");
        }
        assert_eq!(
            parse(&text).as_ref(),
            Ok(s),
            "it reads back as written:\n{text}"
        );
    }

    #[test]
    fn only_a_home_with_no_repositories_says_so() {
        let mut shared = Shared {
            name: "App".into(),
            home: true,
            workflow: SharedWorkflow {
                ignore: vec!["x".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let text = to_text(&shared).unwrap();
        assert_eq!(parse(&text).as_ref(), Ok(&shared), "{text}");
        // What gerdr keeps in its own files never has it.
        assert!(serde_json::to_value(&shared).unwrap().get("home").is_none());
        shared.repos.push(Repo {
            folder: "api".into(),
            url: "u".into(),
        });
        let text = to_text(&shared).unwrap();
        assert!(!text.contains("home = "), "{text}");
        let l = look(&|_| false, &|_| None);
        assert!(!export(&project(), Path::new(HOME), &l).shared.home);
    }

    #[test]
    fn a_typo_is_said() {
        let err = parse("name = \"x\"\n[[workspace]]\nlabel = \"a\"\ndir = \".\"\ntabs = []\n")
            .unwrap_err();
        assert!(err.contains("tabs"), "{err}");
    }

    #[test]
    fn a_side_is_outside_the_home_unless_moved() {
        let mut gerdr = ws("gerdr", "/u/gerdr", Kind::Project, vec![], vec![]);
        let mut api = ws("api", "/w/app/api", Kind::Project, vec![], vec![]);
        let home = Some(Path::new("/w/app"));
        assert!(is_side(&gerdr, home) && !is_side(&api, home));
        // No shared file, no home: no side but those moved there.
        assert!(!is_side(&gerdr, None));
        gerdr.side = Some(false);
        api.side = Some(true);
        assert!(!is_side(&gerdr, home) && is_side(&api, home) && is_side(&api, None));
        // The Cursor app is one, in the home too (ADR 0008), unless moved.
        let mut cursor = ws("Cursor", "/w/app", Kind::Cursor, vec![], vec![]);
        assert!(is_side(&cursor, home) && !is_side(&cursor, None));
        cursor.side = Some(false);
        assert!(!is_side(&cursor, home));
    }
}
