//! A project's settings on the web: what the desktop's project settings
//! panel lists, read from the same rows (`projects::settings_rows`), and a
//! change picked or typed there, sent to the flow daemon, their one writer
//! (ADR 0021).
//!
//! A page sends back the stamp of the settings it showed: a change made on
//! others is refused, as a row's place in a list may be another's by then.
//! It picks only from a row's menu as it is here, by place and label. What
//! needs a window (running a command) isn't in it.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{Answer, Question, Handed, Reply, SaidLine, SaidButton, flow_link, hand_out, project_of, projects, refused, said_reply};
use crate::{
    agents::cli::CliAgent,
    feature::skills,
    flow::Act,
    projects::{
        Project,
        press::{self, CHANGED},
        settings::ProjectSettings,
        settings_rows::{self as rows, Change, Item, Known, Look, Row, Search, Setting, Sheet},
        shared_sync::{self, Now, SharedMark, SharedSync},
    },
    ui::menu::{MenuAction, MenuItem},
};

/// How long what git said of a project's repositories is shown again.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// A project's settings, with what their rows say past them.
struct Seen {
    project: Project,
    stamp: String,
    agents: Vec<CliAgent>,
    skills: skills::Settings,
    listening: Option<Vec<u16>>,
    machines: Vec<String>,
    look: Result<Look, String>,
    /// The project beside its shared file, or what is wrong with the file.
    shared: Option<Result<(Now, SharedSync), String>>,
    /// The shared file compared (see `shared_sync::compare`).
    compare: Result<(Vec<String>, bool), String>,
}

impl Seen {
    fn read(id: &str) -> Result<Self, Reply> {
        let failed = |why: String| Reply::error(502, &why);
        let mut project = project_of(id)?;
        let (settings, stamp) = settings_of(id).map_err(failed)?;
        settings.apply(&mut project);
        let (agents, skills, listening) = flow_link::with_view(|v| {
            let listening = rows::listening(v, id);
            (v.cli_agents.clone(), v.skills.clone(), listening)
        })
        .map_err(failed)?;
        let config = crate::config::load();
        Ok(Self {
            look: look(&project),
            shared: shared_sync::beside(&project, &config.agents),
            compare: shared_sync::compare(&project, &config.agents),
            machines: config.machines.into_keys().collect(),
            project,
            stamp,
            agents,
            skills,
            listening,
        })
    }

    fn marks(&self) -> &[SharedMark] {
        match &self.shared {
            Some(Ok((_, sync))) => sync.marks(),
            _ => &[],
        }
    }

    fn known(&self) -> Known<'_> {
        let look = self.look.as_ref().ok();
        Known {
            agents: &self.agents,
            skills: &self.skills,
            machines: self.machines.clone(),
            repos: look.map_or(&[], |l| &l.repos),
            marks: self.marks(),
            shared_file: matches!(self.shared, Some(Ok(_))),
            pages: look.map_or(&[], |l| &l.pages),
            listening: self.listening.clone(),
            // No tab here to run a command in.
            shown: false,
            home: crate::home_dir(),
            file: crate::projects::home::of(&self.project)
                .and_then(|home| crate::projects::shared::workflow_in(&home).ok().flatten()),
        }
    }

    /// What the menu of the row `item` offers here.
    fn offers(&self, item: &Item) -> Vec<MenuItem> {
        let mut items = rows::menu(&self.project, item, &self.known());
        items.retain(|i| i.note || here(&i.action));
        items
    }
}

/// Whether a menu's row can be done from a page.
fn here(action: &MenuAction) -> bool {
    matches!(
        action,
        MenuAction::ProjectSetting(_)
            | MenuAction::EditSetting(_)
            | MenuAction::PortShared { .. }
            | MenuAction::TakeShared { .. }
            | MenuAction::ShareProject(_)
    )
}

/// The repositories of `project`, as found at most `LOOK_AGAIN` ago.
fn look(project: &Project) -> Result<Look, String> {
    type Looked = (Search, Instant, Result<Look, String>);
    static LOOKED: LazyLock<Mutex<HashMap<String, Looked>>> = LazyLock::new(Mutex::default);
    let held = || LOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    let (dirs, ignore, bases) = crate::features::root_search(project);
    let others: Vec<PathBuf> = (projects().iter().filter(|p| p.id != project.id))
        .flat_map(|p| p.workspaces.iter().map(|w| w.dir.clone()))
        .collect();
    let search = Search {
        dirs,
        others,
        ignore,
        bases,
        // What runs in its terminals is the desktop's to know.
        seen: Vec::new(),
        run: project.workflow.run.clone(),
    };
    if let Some((of, at, look)) = held().get(&project.id)
        && *of == search
        && at.elapsed() < LOOK_AGAIN
    {
        return look.clone();
    }
    let look = search.look();
    if let Err(why) = &look {
        tracing::warn!("web: finding the repositories of {}: {why}", project.id);
    }
    held().insert(project.id.clone(), (search, Instant::now(), look.clone()));
    look
}

/// A project's settings as its Settings tab draws them, and as settings.js
/// reads them back from the page (`#set-data`).
#[derive(serde::Serialize)]
pub(super) struct SettingsPage {
    pub id: String,
    pub name: String,
    pub stamp: String,
    pub pages: Vec<SheetPage>,
    /// What is wrong with the shared file.
    pub error: Option<String>,
    pub compare: Compared,
}

/// One of the desktop panel's pages: a section, or a repository's.
#[derive(serde::Serialize)]
pub(super) struct SheetPage {
    /// Where it opens: `["features"]`, `["repositories", "api"]`.
    pub path: Vec<String>,
    pub title: String,
    pub tag: &'static str,
    pub rows: Vec<SettingRow>,
    pub error: Option<String>,
    pub note: Option<&'static str>,
}

/// The shared file compared, for settings.js's Compare.
#[derive(serde::Serialize, Default)]
pub(super) struct Compared {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A row of a page, with what it is set with.
#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum SettingRow {
    /// A stage, set a part each.
    Stage { label: String, parts: Vec<Part> },
    /// A repository's link to its page.
    Repo { label: String, value: String, mark: String, path: Vec<String> },
    /// A list's title; a list the shared file gives says so.
    Heading {
        label: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        mark: Option<String>,
    },
    Note { label: String },
    /// A list's title that adds a line to it.
    Head(SettingView),
    /// A line of a list.
    Line(SettingView),
    /// The choices shown at once.
    Choice(SettingView),
    Value(SettingView),
}

/// A row's setting: `ask` what a field or menu for it asks.
#[derive(serde::Serialize)]
pub(super) struct SettingView {
    pub item: Item,
    pub label: String,
    pub ask: String,
    pub value: String,
    pub quiet: bool,
    pub mark: String,
    pub choices: Vec<&'static str>,
    pub on: usize,
    pub menu: Vec<Offer>,
}

/// A stage's agent, skills or machine.
#[derive(serde::Serialize)]
pub(super) struct Part {
    pub item: Item,
    pub name: &'static str,
    pub ask: String,
    pub value: String,
    pub quiet: bool,
    pub menu: Vec<Offer>,
}

/// A row of a menu as the page offers it: a note, what a field opens for,
/// or a pick, sent back by its place.
#[derive(serde::Serialize)]
pub(super) struct Offer {
    pub label: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub note: bool,
    #[serde(flatten)]
    pub edit: Option<Editing>,
}

/// What a field opens for: `edit` the item it sets, with `text` in it.
#[derive(serde::Serialize)]
pub(super) struct Editing {
    pub edit: Item,
    pub text: String,
    pub hint: &'static str,
}

/// The settings page of project `id`, or why it can't be read.
pub(super) fn page(id: &str) -> Result<SettingsPage, String> {
    Seen::read(id).map(|seen| page_of(&seen)).map_err(|reply| reply.why())
}

fn page_of(seen: &Seen) -> SettingsPage {
    let known = seen.known();
    let sheets = rows::sheets(&seen.project, &known);
    let pages = (sheets.into_iter())
        .map(|(sheet, title, tag)| {
            // A list's lines are asked for by its title.
            let mut under = title.clone();
            let rows = (rows::sheet_rows(&sheet, &seen.project, &known).into_iter())
                .map(|row| row_of(seen, row, &title, &mut under))
                .collect();
            let error = match &seen.look {
                Err(why) if sheet == Sheet::Section(rows::REPOS) => {
                    Some(format!("Couldn't find the repositories: {why}"))
                }
                _ => None,
            };
            let note = (sheet == Sheet::Section(rows::FEATURES)).then_some("Stages are only yours");
            let path = match &sheet {
                Sheet::Section(tab) => vec![rows::SECTIONS[*tab].to_lowercase().replace(' ', "-")],
                Sheet::Repo(name) => vec![rows::SECTIONS[rows::REPOS].to_lowercase(), name.clone()],
            };
            SheetPage { path, title, tag, rows, error, note }
        })
        .collect();
    let error = match &seen.shared {
        Some(Err(why)) => Some(why.clone()),
        _ => None,
    };
    let name = &seen.project.name;
    let compare = match &seen.compare {
        Ok((lines, true)) => Compared {
            title: format!("{name}'s shared file, with all that differs ported"),
            lines: Some(lines.clone()),
            error: None,
        },
        Ok((lines, false)) => Compared {
            title: format!("No shared file: what Share would write for {name}"),
            lines: Some(lines.clone()),
            error: None,
        },
        Err(why) => Compared {
            title: "Compare with the shared file".into(),
            lines: None,
            error: Some(why.clone()),
        },
    };
    SettingsPage {
        id: seen.project.id.clone(),
        name: seen.project.name.clone(),
        stamp: seen.stamp.clone(),
        pages,
        error,
        compare,
    }
}

/// A row of page `title`, with what it is set with: a stage's settings a
/// part each, a repository's link, a list's title or one of its lines, the
/// choices shown at once, or a value. `under` is the title it is under.
fn row_of(seen: &Seen, row: Row, title: &str, under: &mut String) -> SettingRow {
    let menu = |item: &Item| -> Vec<Offer> {
        let offers = seen.offers(item);
        offers.iter().map(|i| offer_of(seen, i)).collect()
    };
    let label = row.cells[0].clone();
    if let Item::Stage(stage) = row.item {
        // A dash stands for what the stage doesn't have.
        let cells = (["Agent", "Skills", "Machine"].into_iter()).zip(&row.cells[1..]);
        let parts = (Item::stage_parts(stage).into_iter().zip(cells))
            .filter(|(_, (_, cell))| *cell != "\u{2014}")
            .map(|(item, (name, cell))| Part {
                menu: menu(&item),
                item,
                name,
                ask: format!("{label}: {name}"),
                value: rows::short(cell),
                quiet: rows::is_default(cell),
            })
            .collect();
        return SettingRow::Stage { label, parts };
    }
    let last = row.cells.last().map_or("", String::as_str);
    // A Shared file page row ends in its advice, not in a Shared file cell.
    let mark = match row.item {
        Item::Shared(_) => last.to_owned(),
        _ => rows::shared_said(last),
    };
    let value = row.cells[1].clone();
    if let Item::Repo(name) = &row.item {
        let value = format!("From {value}; features change it: {}", row.cells[2]);
        let path = vec![rows::SECTIONS[rows::REPOS].to_lowercase(), name.clone()];
        return SettingRow::Repo { label, value, mark, path };
    }
    let item = row.item;
    match item {
        // A list the shared file gives says so on its title.
        Item::Heading => {
            let mark = (!mark.is_empty()).then_some(mark);
            return SettingRow::Heading { label, mark };
        }
        Item::Note => return SettingRow::Note { label },
        _ => {}
    }
    let choices: Vec<&'static str> = item.choices().into_iter().map(|(label, _)| label).collect();
    let adds = item.adds() || matches!(item, Item::AddLine(_));
    let ask = match &item {
        Item::AddLine(_) => title.to_owned(),
        _ if adds => {
            under.clone_from(&label);
            label.clone()
        }
        _ if item.listed() && label.is_empty() => under.clone(),
        _ => label.clone(),
    };
    let listed = item.listed();
    let setting = SettingView {
        menu: menu(&item),
        quiet: !row.removable || rows::is_default(&value),
        item,
        label,
        ask,
        value,
        mark,
        on: row.on,
        choices,
    };
    match () {
        _ if adds => SettingRow::Head(setting),
        _ if listed => SettingRow::Line(setting),
        _ if !setting.choices.is_empty() => SettingRow::Choice(setting),
        _ => SettingRow::Value(setting),
    }
}

fn offer_of(seen: &Seen, offer: &MenuItem) -> Offer {
    let edit = match &offer.action {
        MenuAction::EditSetting(item) if !offer.note => Some(Editing {
            edit: item.clone(),
            text: rows::field_text(&seen.project, item).unwrap_or_default(),
            hint: item.placeholder(),
        }),
        _ => None,
    };
    Offer { label: offer.label.clone(), note: offer.note, edit }
}

/// What a page asks of a row: `text` typed in its field, `pick`, the place
/// and label of what was picked from its menu, or `choice`, those of one of
/// the choices it shows.
#[derive(serde::Deserialize)]
struct Ask {
    item: Item,
    base: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    pick: Option<(usize, String)>,
    #[serde(default)]
    choice: Option<(usize, String)>,
    #[serde(default)]
    confirm: bool,
    /// What the question a yes answers showed (`press::Press::Ask`).
    #[serde(default)]
    seen: String,
}

/// Do what a page asks (`Ask`) of project `id`'s settings.
pub(super) fn change(id: &str, args: Value) -> Reply {
    let Ok(ask) = serde_json::from_value::<Ask>(args) else {
        return Reply::error(400, "Bad request");
    };
    let seen = match Seen::read(id) {
        Ok(seen) => seen,
        Err(reply) => return reply,
    };
    if seen.stamp != ask.base {
        return refused(CHANGED.into());
    }
    if let Some(text) = &ask.text {
        return match rows::typed(&seen.project, &ask.item, text, &seen.known()) {
            Ok(Some(to)) => said_reply(set(seen.project, seen.stamp, to)),
            Ok(None) => said_reply(Answer::default()),
            Err(why) => refused(why),
        };
    }
    if let Some((at, label)) = ask.choice {
        let picked = ask.item.choices().into_iter().nth(at);
        return match picked.filter(|(is, _)| *is == label) {
            Some((_, to)) => said_reply(set(seen.project, seen.stamp, to)),
            None => refused(CHANGED.into()),
        };
    }
    let Some((at, label)) = ask.pick else {
        return Reply::error(400, "Bad request");
    };
    let picked = seen.offers(&ask.item).into_iter().nth(at);
    match picked.filter(|i| i.label == label).map(|i| i.action) {
        Some(MenuAction::ProjectSetting(change)) => {
            let went = set(seen.project, seen.stamp, change.to);
            match change.reopen && went.error.is_none() {
                // A skill is one of several ticked: the menu opens again.
                true => Reply::json(&json!({ "said": went.said, "again": true })),
                false => said_reply(went),
            }
        }
        Some(MenuAction::PortShared { key, .. }) => port(seen, &key, ask.confirm.then_some(&ask.seen)),
        Some(MenuAction::TakeShared { key, .. }) => take(seen, key),
        Some(MenuAction::ShareProject(_)) => share(seen),
        _ => refused(CHANGED.into()),
    }
}

/// Make `change`, a toast's Undo, whatever the settings are by now.
pub(super) fn undo(change: Change) -> Answer {
    match settled(&change.project) {
        Ok((project, stamp)) => set(project, stamp, change.to),
        Err(why) => Answer {
            error: Some(why),
            ..Answer::default()
        },
    }
}

/// Put back what a Take or Port changed, a toast's Undo.
pub(super) fn undo_shared(undo: shared_sync::Undo) -> Answer {
    let ported = undo.file.clone();
    let put = settled(&undo.project).and_then(|(mut project, stamp)| {
        let text = undo.put_back(&mut project)?;
        let settings = ProjectSettings::of(&project);
        if let Err(why) = set_settings(&project.id, settings, stamp) {
            // Settings not put back: neither is the file, so the two agree.
            if let Some((path, _, wrote)) = ported
                && let Err(err) = std::fs::write(&path, wrote)
            {
                tracing::warn!("Couldn't write {} again: {err}", path.display());
            }
            return Err(why);
        }
        Ok(text)
    });
    match put {
        Ok(text) => Answer {
            said: vec![SaidLine::new(text, "success")],
            ..Answer::default()
        },
        Err(why) => Answer {
            error: Some(why),
            ..Answer::default()
        },
    }
}

/// Project `id`'s settings as the flow daemon holds them, and their stamp.
fn settings_of(id: &str) -> Result<(ProjectSettings, String), String> {
    let project = id.to_owned();
    let held = flow_link::ask(crate::flow::ask::SettingsOf { project })?;
    Ok((held.settings, held.stamp))
}

/// Make project `project`'s settings `settings`, changed from those of stamp
/// `base`: `press::CHANGED` when they changed meanwhile.
fn set_settings(project: &str, settings: ProjectSettings, base: String) -> Result<(), String> {
    use crate::flow::ask::{SetSettings, SettingsSet};
    let project = project.to_owned();
    match flow_link::ask(SetSettings { project, settings, base: Some(base) })? {
        SettingsSet::Saved => Ok(()),
        SettingsSet::Newer { .. } => Err(press::CHANGED.into()),
    }
}

/// Project `id` with its settings as the flow daemon holds them, and their stamp.
fn settled(id: &str) -> Result<(Project, String), String> {
    let mut project = project_of(id).map_err(|_| "gerdr has no such project".to_owned())?;
    let (settings, stamp) = settings_of(id)?;
    settings.apply(&mut project);
    Ok((project, stamp))
}

/// Set `to` in `project`, whose settings are of stamp `base`.
fn set(mut project: Project, base: String, to: Setting) -> Answer {
    let was = rows::current(&project, &to);
    if was == to {
        return Answer::default();
    }
    rows::put(&mut project, to.clone());
    if let Err(why) = set_settings(&project.id, ProjectSettings::of(&project), base) {
        return Answer {
            error: Some(press::unsaved(&project.name, &why)),
            ..Answer::default()
        };
    }
    let mut said = Vec::new();
    if matches!(to, Setting::Pages(..)) {
        said.extend(show_pages(&project));
    }
    let undo = hand_out(Handed::Setting(Change {
        project: project.id,
        to: was,
        reopen: false,
    }));
    let button = Some(SaidButton::Flow { label: "Undo".into(), flow: undo });
    said.push(SaidLine { button, ..SaidLine::new(rows::told(&to), "success") });
    Answer {
        said,
        ..Answer::default()
    }
}

/// Have `project`'s running sandboxes open the pages set: what to say of
/// one that couldn't.
fn show_pages(project: &Project) -> Option<SaidLine> {
    let changed = flow_link::with_view(|v| rows::pages_changed(v, &project.id, &project.workflow));
    let failed = changed.and_then(|changed| {
        changed.into_iter().try_for_each(|(slug, change)| {
            let change = Box::new(change);
            match flow_link::command(&project.id, &slug, Act::Sandbox { change }) {
                crate::flow::outcome::Outcome::NotDone(why) => Err(why),
                _ => Ok(()),
            }
        })
    });
    let why = failed.err()?;
    tracing::warn!("web: the sandbox pages of {}: {why}", project.id);
    let text = rows::pages_kept(&why);
    Some(SaidLine::new(text, "warning"))
}

/// Write the user's item `key` into the project's shared file, once the
/// page confirms what that changes in it (`yes`: what the question showed).
fn port(seen: Seen, key: &str, yes: Option<&str>) -> Reply {
    let porting = (seen.shared.as_ref())
        .map(|shared| shared.as_ref().map(|(now, _)| now.porting(key)).map_err(Clone::clone));
    match press::port(porting, yes) {
        press::Press::Refused(why) => return refused(why),
        press::Press::Ask {
            title, body, go, seen, ..
        } => {
            let with = Some(json!({ "seen": seen }));
            return said_reply(Answer::asks(Question { title, body, go: go.into(), with, ..Question::default() }));
        }
        press::Press::Go { .. } => {}
    }
    let Some(Ok((now, _))) = &seen.shared else {
        return refused(press::NO_SHARED.into());
    };
    let name = now.porting(key).0;
    let mut project = seen.project.clone();
    let (path, undo) = match shared_sync::port(&mut project, now, key) {
        Ok((path, _, undo)) => (path, undo),
        Err(why) => return refused(why),
    };
    let file = crate::sys::paths::tilde(&path, crate::home_dir().as_deref());
    tracing::info!("web: ported {name} to {file}");
    let base = ProjectSettings::of(&project);
    if let Err(why) = set_settings(&project.id, base, seen.stamp) {
        // The file is written all the same.
        let why = press::unsaved(&project.name, &why);
        return refused(format!("Ported {name} to {file}, but: {why}"));
    }
    let text = format!("Ported {name} to {file}: commit it for the team");
    said_undo(text, undo)
}

/// Say `text` with an Undo of `undo`.
fn said_undo(text: String, undo: shared_sync::Undo) -> Reply {
    let undo = hand_out(Handed::Shared(Box::new(undo)));
    let button = json!({ "label": "Undo", "flow": undo });
    Reply::json(&json!({ "said": [{ "text": text, "level": "success", "button": button }] }))
}

/// Take item `key` of the project's shared file over the user's, or each
/// one marked Shared changed (`None`), as its project press plan says
/// (`press::take`): one that opens or closes panes is a window's.
fn take(seen: Seen, key: Option<String>) -> Reply {
    let (now, mut sync) = match seen.shared {
        Some(Ok(shared)) => shared,
        Some(Err(why)) => return refused(why),
        None => return refused(press::NO_SHARED.into()),
    };
    let mut project = seen.project;
    let undo = shared_sync::Undo::before(&project);
    let effects = sync.take(&mut project, &now, key);
    if let press::Press::Refused(why) = press::take(&project.name, &effects, false) {
        return refused(why);
    }
    let (text, errors, _) = shared_sync::told(&effects);
    if text.is_empty() {
        return refused(errors.join("; "));
    }
    let undo = undo.done(&project);
    if let Err(why) = set_settings(&project.id, ProjectSettings::of(&project), seen.stamp) {
        return refused(press::unsaved(&project.name, &why));
    }
    let undo = hand_out(Handed::Shared(Box::new(undo)));
    let button = json!({ "label": "Undo", "flow": undo });
    let mut said: Vec<Value> = (errors.into_iter())
        .map(|why| json!({ "text": why, "level": "error" }))
        .collect();
    said.push(json!({ "text": text, "level": "success", "button": button }));
    Reply::json(&json!({ "said": said }))
}

/// Write the project's shared file, which it has none of.
fn share(seen: Seen) -> Reply {
    let config = crate::config::load();
    let home = crate::projects::home::of(&seen.project);
    let path = home.map(|home| home.join(crate::projects::shared::FILE));
    let file = (path.as_ref()).map(|p| crate::sys::paths::tilde(p, crate::home_dir().as_deref()));
    let there = path.as_ref().is_some_and(|p| p.is_file());
    if let press::Press::Refused(why) =
        press::share(&seen.project.name, file.as_deref().map(|f| (f, there)))
    {
        return refused(why);
    }
    match crate::projects::shared::share(&seen.project, &config.agents) {
        Ok((path, left_out)) => {
            let file = crate::sys::paths::tilde(&path, crate::home_dir().as_deref());
            tracing::info!("web: wrote {file}");
            let text = press::wrote(&file, left_out);
            Reply::json(&json!({ "said": [{ "text": text, "level": "success" }] }))
        }
        Err(why) => refused(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen() -> Seen {
        let mut project: Project = serde_json::from_value(json!({
            "id": "p", "name": "P", "session": "p", "created": 0, "last_used": 0,
        }))
        .unwrap();
        let w = &mut project.workflow;
        w.verify
            .insert("api".into(), vec!["cargo test".into(), "a\nb".into()]);
        project.before_start = "make up".into();
        Seen {
            project,
            stamp: "s".into(),
            agents: Vec::new(),
            skills: skills::Settings::default(),
            listening: None,
            machines: vec!["box".into()],
            look: Err("no git".into()),
            shared: None,
            compare: Ok((vec!["+ name = \"app\"".into()], false)),
        }
    }

    #[test]
    fn the_page_has_every_page_of_the_panel_and_only_what_it_can_do() {
        let seen = seen();
        let page = serde_json::to_value(page_of(&seen)).unwrap();
        let pages = page["pages"].as_array().unwrap();
        let sheets = rows::sheets(&seen.project, &seen.known());
        assert_eq!(pages.len(), sheets.len());
        for (page, (sheet, ..)) in pages.iter().zip(&sheets) {
            let panel = rows::sheet_rows(sheet, &seen.project, &seen.known());
            let rows = page["rows"].as_array().unwrap();
            assert_eq!(rows.len(), panel.len());
            for (row, was) in rows.iter().zip(&panel) {
                let set: Vec<&Value> = match row["kind"].as_str().unwrap() {
                    // It leads to its own page.
                    "repo" => {
                        assert!(pages.iter().any(|p| p["path"] == row["path"]), "{row}");
                        continue;
                    }
                    "stage" => row["parts"].as_array().unwrap().iter().collect(),
                    // Nothing changes it.
                    "heading" | "note" => continue,
                    _ => {
                        let item: Item = serde_json::from_value(row["item"].clone()).unwrap();
                        assert_eq!(item, was.item);
                        vec![row]
                    }
                };
                assert_ne!(set.len(), 0, "{row}");
                for one in set {
                    assert_ne!(one["menu"], json!([]), "{one}");
                    assert_ne!(one["ask"], "", "{one}");
                }
            }
        }
        // Without a shared file, Compare shows what Share would write.
        assert!(
            page["compare"]["title"]
                .as_str()
                .unwrap()
                .starts_with("No shared file")
        );
        assert_eq!(page["compare"]["lines"][0], "+ name = \"app\"");
        // What was found wrong is said; nothing runs from here.
        let repos = pages.iter().find(|p| p["path"] == json!(["repositories"]));
        let error = repos.unwrap()["error"].as_str().unwrap();
        assert!(error.contains("no git"));
        assert!(!page.to_string().contains("Run now"));
    }

    #[test]
    fn a_row_says_what_it_is_set_with() {
        let page = serde_json::to_value(page_of(&seen())).unwrap();
        let find = |path: &str, label: &str| {
            let pages = page["pages"].as_array().unwrap();
            let of = pages.iter().find(|p| p["path"].to_string().contains(path));
            let rows = of.unwrap()["rows"].as_array().unwrap();
            rows.iter().find(|r| r["label"] == label).unwrap().clone()
        };
        let parts = |label| {
            let stage = find("features", label);
            let parts = stage["parts"].as_array().unwrap().clone();
            parts.iter().map(|p| p["name"].clone()).collect::<Vec<_>>()
        };
        assert_eq!(parts("Verify"), ["Machine"]);
        assert_eq!(parts("Build"), ["Agent", "Skills", "Machine"]);
        assert_eq!(find("features", "How features end")["kind"], "heading");
        let same = find("features", "Build's agent reviews its own code");
        assert_eq!(
            (&same["kind"], &same["mark"]),
            (&json!("choice"), &json!("never shared"))
        );
        let retro = find("features", "Retro");
        assert_eq!(
            (&retro["kind"], &retro["on"]),
            (&json!("choice"), &json!(1))
        );
        assert_eq!(find("project", "Start commands")["kind"], "value");
        assert_eq!(find("api", "Checks")["kind"], "head");
        // A line's field says which list it is of.
        let line = find("api", "");
        assert_eq!(
            (&line["kind"], &line["ask"]),
            (&json!("line"), &json!("Checks"))
        );
    }

    #[test]
    fn a_field_opens_with_what_is_set_and_one_of_several_lines_has_none() {
        let seen = seen();
        let line = |i| Item::Line(rows::List::Checks, "api".into(), Some(i));
        let edit = |item: &Item| {
            let offers = seen.offers(item);
            let found = offers.iter().map(|i| serde_json::to_value(offer_of(&seen, i)).unwrap());
            found.into_iter().find(|o| o.get("edit").is_some())
        };
        let first = edit(&line(0)).unwrap();
        assert_eq!(first["text"], "cargo test");
        assert_eq!(first["edit"], json!(line(0)));
        assert_eq!(edit(&line(1)), None);
        assert_eq!(edit(&Item::Before).unwrap()["text"], "make up");
    }

    #[test]
    fn a_bad_ask_is_refused() {
        let post = |body: Value| change("no-such", body).status;
        assert_eq!(post(json!({})), 400);
        assert_eq!(post(json!({ "item": "Nope", "base": "s" })), 400);
        assert_eq!(
            post(json!({ "item": "Ship", "base": "s", "text": "" })),
            404
        );
    }
}
