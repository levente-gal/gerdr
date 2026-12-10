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

use super::{Handed, Reply, Went, flow_link, hand_out, project_of, projects, said_reply};
use crate::{
    agents::cli::CliAgent,
    feature::skills,
    flow::Act,
    projects::{
        Project,
        settings::ProjectSettings,
        settings_rows::{self as rows, Change, Item, Known, Look, Search, Setting},
        shared_sync::{self, Now, SharedMark, SharedSync},
    },
    ui::menu::{MenuAction, MenuItem},
};

/// How long what git said of a project's repositories is shown again.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// What a change made on settings since changed says.
const CHANGED: &str = "The settings changed meanwhile: look again";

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
}

impl Seen {
    fn read(id: &str) -> Result<Self, Reply> {
        let failed = |why: String| Reply::error(502, &why);
        let mut project = project_of(id)?;
        let (settings, stamp) = flow_link::settings(id).map_err(failed)?;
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
            pages: look.map_or(&[], |l| &l.pages),
            listening: self.listening.clone(),
            // No tab here to run a command in.
            shown: false,
            home: crate::home_dir(),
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
            | MenuAction::PortShared(_)
            | MenuAction::TakeShared(Some(_))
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

/// The settings page of project `id`; with none, the projects to pick from.
pub(super) fn page(id: &str) -> Reply {
    if id.is_empty() {
        let all: Vec<Value> = (projects().iter())
            .map(|p| json!({ "id": p.id, "name": p.name }))
            .collect();
        return Reply::json(&json!({ "projects": all }));
    }
    match Seen::read(id) {
        Ok(seen) => Reply::json(&page_json(&seen)),
        Err(reply) => reply,
    }
}

fn page_json(seen: &Seen) -> Value {
    let known = seen.known();
    let sections: Vec<Value> = (rows::SECTIONS.iter().enumerate())
        .map(|(tab, title)| {
            let rows: Vec<Value> = (rows::rows(tab, &seen.project, &known).into_iter())
                .map(|row| {
                    let menu: Vec<Value> = (seen.offers(&row.item).iter())
                        .map(|i| offer_json(seen, i))
                        .collect();
                    json!({ "item": row.item, "cells": row.cells, "menu": menu })
                })
                .collect();
            let error = match &seen.look {
                Err(why) if tab == rows::REPOS => {
                    Some(format!("Couldn't find the repositories: {why}"))
                }
                _ => None,
            };
            let note = (tab == rows::AGENTS).then_some("Only yours, never shared");
            json!({
                "title": title, "columns": rows::columns(tab), "rows": rows,
                "error": error, "note": note,
            })
        })
        .collect();
    let shared_error = match &seen.shared {
        Some(Err(why)) => Some(why),
        _ => None,
    };
    json!({
        "id": seen.project.id, "name": seen.project.name, "stamp": seen.stamp,
        "sections": sections, "error": shared_error,
    })
}

/// A row of a menu as the page offers it: a note, what a field opens for,
/// or a pick, sent back by its place.
fn offer_json(seen: &Seen, offer: &MenuItem) -> Value {
    if offer.note {
        return json!({ "label": offer.label, "note": true });
    }
    match &offer.action {
        MenuAction::EditSetting(item) => json!({
            "label": offer.label,
            "edit": item,
            "text": rows::field_text(&seen.project, item).unwrap_or_default(),
            "hint": item.placeholder(),
        }),
        _ => json!({ "label": offer.label }),
    }
}

/// What a page asks of a row: `text` typed in its field, or `pick`, the
/// place and label of what was picked from its menu.
#[derive(serde::Deserialize)]
struct Ask {
    item: Item,
    base: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    pick: Option<(usize, String)>,
    #[serde(default)]
    confirm: bool,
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
            Ok(None) => said_reply(Went::default()),
            Err(why) => refused(why),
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
        Some(MenuAction::PortShared(key)) => port(seen, &key, ask.confirm),
        Some(MenuAction::TakeShared(Some(key))) => take(seen, key),
        _ => refused(CHANGED.into()),
    }
}

fn refused(why: String) -> Reply {
    said_reply(Went {
        error: Some(why),
        ..Went::default()
    })
}

/// Make `change`, a toast's Undo, whatever the settings are by now.
pub(super) fn undo(change: Change) -> Went {
    let read = project_of(&change.project)
        .map_err(|_| "gerdr has no such project".to_owned())
        .and_then(|mut project| {
            let (settings, stamp) = flow_link::settings(&change.project)?;
            settings.apply(&mut project);
            Ok((project, stamp))
        });
    match read {
        Ok((project, stamp)) => set(project, stamp, change.to),
        Err(why) => Went {
            error: Some(why),
            ..Went::default()
        },
    }
}

/// Set `to` in `project`, whose settings are of stamp `base`.
fn set(mut project: Project, base: String, to: Setting) -> Went {
    let was = rows::current(&project, &to);
    if was == to {
        return Went::default();
    }
    rows::put(&mut project, to.clone());
    if let Err(why) = flow_link::set_settings(&project.id, ProjectSettings::of(&project), base) {
        return Went {
            error: Some(why),
            ..Went::default()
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
    said.push(json!({
        "text": rows::told(&to), "level": "success",
        "button": { "label": "Undo", "flow": undo },
    }));
    Went {
        said,
        ..Went::default()
    }
}

/// Have `project`'s running sandboxes open the pages set: what to say of
/// one that couldn't.
fn show_pages(project: &Project) -> Option<Value> {
    let changed = flow_link::with_view(|v| rows::pages_changed(v, &project.id, &project.workflow));
    let failed = changed.and_then(|changed| {
        changed.into_iter().try_for_each(|(slug, change)| {
            let change = Box::new(change);
            match flow_link::command(&project.id, &slug, Act::Sandbox { change })? {
                crate::flow::Reply::Error { why } => Err(why),
                _ => Ok(()),
            }
        })
    });
    let why = failed.err()?;
    tracing::warn!("web: the sandbox pages of {}: {why}", project.id);
    let text = format!("A running sandbox keeps its pages: {why}");
    Some(json!({ "text": text, "level": "warning" }))
}

/// Write the user's item `key` into the project's shared file, once the
/// page confirms what that changes in it.
fn port(seen: Seen, key: &str, confirm: bool) -> Reply {
    let Some(Ok((now, _))) = &seen.shared else {
        return refused("This project has no shared file now".into());
    };
    let (name, body) = now.porting(key);
    let Some(body) = body else {
        let text = format!("The shared file has {name} as you have it");
        return Reply::json(&json!({ "said": [{ "text": text }] }));
    };
    if !confirm {
        let title = format!("Port {name} to the shared file?");
        let asks = json!({ "title": title, "body": body, "go": "Port" });
        return Reply::json(&json!({ "said": [], "asks": asks }));
    }
    let mut project = seen.project.clone();
    let path = match shared_sync::port(&mut project, now, key) {
        Ok((path, _)) => path,
        Err(why) => return refused(why),
    };
    let file = crate::sys::paths::tilde(&path, crate::home_dir().as_deref());
    tracing::info!("web: ported {name} to {file}");
    let base = ProjectSettings::of(&project);
    if let Err(why) = flow_link::set_settings(&project.id, base, seen.stamp) {
        // The file is written all the same.
        return refused(format!("Ported {name} to {file}, but: {why}"));
    }
    let text = format!("Ported {name} to {file}: commit it for the team");
    Reply::json(&json!({ "said": [{ "text": text, "level": "success" }] }))
}

/// Take item `key` of the project's shared file over the user's.
fn take(seen: Seen, key: String) -> Reply {
    use shared_sync::Effect;
    let Some(Ok((now, mut sync))) = seen.shared else {
        return refused("This project has no shared file now".into());
    };
    let mut project = seen.project;
    let mut text = String::new();
    for effect in sync.take(&mut project, &now, Some(key)) {
        match effect {
            Effect::Notice(took) => text = took,
            Effect::Error(why) => return refused(why),
            // No row of the page is a workspace.
            Effect::Workspace { .. } => return refused(CHANGED.into()),
        }
    }
    keep_shared(project, seen.stamp, text)
}

/// Keep what `project` and its shared file came to, saying `text`.
fn keep_shared(project: Project, base: String, text: String) -> Reply {
    match flow_link::set_settings(&project.id, ProjectSettings::of(&project), base) {
        Ok(()) => Reply::json(&json!({ "said": [{ "text": text, "level": "success" }] })),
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
        }
    }

    #[test]
    fn the_page_has_every_row_of_the_panel_and_only_what_it_can_do() {
        let seen = seen();
        let page = page_json(&seen);
        let sections = page["sections"].as_array().unwrap();
        assert_eq!(sections.len(), rows::SECTIONS.len());
        for (tab, section) in sections.iter().enumerate() {
            let panel = rows::rows(tab, &seen.project, &seen.known());
            assert_eq!(section["rows"].as_array().unwrap().len(), panel.len());
            for row in section["rows"].as_array().unwrap() {
                // Each can be changed, and comes back as the row it is.
                assert_ne!(row["menu"], json!([]), "{row}");
                let item: Item = serde_json::from_value(row["item"].clone()).unwrap();
                assert!(panel.iter().any(|r| r.item == item));
                // A row's cells have a title each.
                let cells = row["cells"].as_array().unwrap().len();
                assert_eq!(cells, section["columns"].as_array().unwrap().len());
            }
        }
        // What was found wrong is said; nothing runs from here.
        assert!(
            sections[rows::REPOS]["error"]
                .as_str()
                .unwrap()
                .contains("no git")
        );
        assert!(!page.to_string().contains("Run now"));
    }

    #[test]
    fn a_field_opens_with_what_is_set_and_one_of_several_lines_has_none() {
        let seen = seen();
        let line = |i| Item::Line(rows::List::Checks, "api".into(), Some(i));
        let edit = |item: &Item| {
            let offers = seen.offers(item);
            let found = offers.iter().map(|i| offer_json(&seen, i));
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
