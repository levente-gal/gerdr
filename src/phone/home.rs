//! A new project with its home repository, on the web (ADR 0011): the
//! flow daemon looks at the folder and does every step; the web server
//! sends what the user chose and shows where it stands, as a window's
//! form does. Its standing is read from the file the daemon keeps it in.
//! Not here: an agent drafting the home's files, and new repositories
//! with a GitHub repository of their own (the home's own can have one).

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{Reply, flow_link, manage, refused};
use crate::{
    home_dir,
    projects::{
        self, Store,
        home_setup::{
            Ask, Author, Github, NO_OWNERS, RepoFrom, RepoPlan, Review, Standing, Step, Work,
            daemon, is_name, repo_typed, step_words,
        },
        keeper::{Kept, Save},
        menu, shared,
    },
};

/// Project `id`'s home setup, as the daemon last kept it.
fn standing(id: &str) -> Standing {
    // The id comes from the page: never a path out of the data folder.
    if !projects::valid_id(id) {
        return Standing::Idle;
    }
    let raw = std::fs::read(daemon::path(&projects::data_dir(), id)).unwrap_or_default();
    serde_json::from_slice(&raw).unwrap_or(Standing::Idle)
}

fn taken(name: &str) -> bool {
    (Store::load().0.projects.iter()).any(|p| p.name.trim().eq_ignore_ascii_case(name.trim()))
}

/// Look at what a home for a new project called `name` would be: in
/// `folder` (one the daemon proposes, if empty), holding the repositories
/// `repos` names, a line each (an address or `owner/repo` to clone, else
/// the name of a new one). The new project's id, for its page.
pub(super) fn look(name: &str, folder: &str, repos: &str) -> Reply {
    let name = name.trim();
    if name.is_empty() {
        return refused("Write the project's name".into());
    }
    if taken(name) {
        return refused(format!("There is a project called {name} already"));
    }
    let folder = folder.trim();
    let folder = match folder {
        "" => None,
        typed if typed.starts_with(['/', '~']) => menu::expand(typed, home_dir().as_deref()),
        _ => return refused("Write the folder from the top: /… or ~/…".into()),
    };
    let mut plans: Vec<RepoPlan> = Vec::new();
    for line in repos.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match repo_typed(line) {
            Ok(repo) if plans.iter().any(|r| r.folder == repo.folder) => {
                return refused(format!("There are two repositories called {}", repo.folder));
            }
            Ok(repo) => plans.push(repo),
            Err(why) => return refused(format!("{line}: {why}")),
        }
    }
    let id = Store::load().0.new_id(name);
    let ask = Ask::Look {
        name: name.to_owned(),
        folder,
        repos: Some(plans),
    };
    match flow_link::ask(crate::flow::ask::HomeSetup { project: id.clone(), ask }).map_err(String::from) {
        Ok(()) => Reply::json(&json!({ "id": id, "said": [] })),
        Err(why) => refused(why),
    }
}

fn work_of(standing: &Standing) -> Option<&Work> {
    match standing {
        Standing::Working(work) | Standing::Failed { work, .. } | Standing::Done { work, .. } => {
            Some(work)
        }
        _ => None,
    }
}

/// Whether the step that failed goes on from an address the user pastes:
/// a GitHub repository gerdr couldn't make.
fn wants_url(work: &Work) -> bool {
    match work.steps.iter().find(|(_, done)| !done) {
        Some((Step::Github | Step::Push, _)) => true,
        Some((Step::Repo(folder), _)) => (work.plan.repos.iter())
            .any(|r| r.folder == *folder && matches!(r.from, RepoFrom::New { github: Some(_) })),
        _ => false,
    }
}

/// A review, as the page shows it to change.
fn review_json(review: &Review) -> Value {
    let plan = &review.plan;
    let repos: Vec<String> = (plan.repos.iter())
        .map(|repo| match &repo.from {
            RepoFrom::Here { .. } => format!("{}: already there", repo.folder),
            RepoFrom::Clone { url } => format!("{}: cloned from {url}", repo.folder),
            RepoFrom::New { github: None } => format!("{}: new and empty", repo.folder),
            RepoFrom::New { github: Some(_) } => {
                format!("{}: new, with a private GitHub repository", repo.folder)
            }
        })
        .collect();
    let github = plan.github.clone();
    let owner = (github.as_ref())
        .and_then(|g| review.owners.iter().position(|o| *o == g.owner))
        .unwrap_or(0);
    let github_name = github.as_ref().map_or_else(
        || format!("{}-ai-setup", projects::slugify(&plan.name, &[])),
        |g| g.name.clone(),
    );
    json!({
        "folder": manage::shown(&plan.folder),
        "notes": review.notes,
        "repos": repos,
        "toml": plan.project_toml,
        "agents": plan.agents_md,
        "entries": plan.entries,
        "left_out": review.left_out,
        "author": plan.author,
        "github": github.is_some(),
        "owners": review.owners,
        "owner": owner,
        "github_name": github_name,
    })
}

/// Project `id`'s home setup page.
pub(super) fn page(id: &str) -> Reply {
    let standing = standing(id);
    let mut name = projects::read_saved(id).map(|(p, _)| p.name).ok();
    let mut page = json!({ "id": id, "state": "idle" });
    if let Standing::Review(review) = &standing {
        name.get_or_insert_with(|| review.plan.name.clone());
        page["state"] = "review".into();
        page["review"] = review_json(review);
    }
    match &standing {
        Standing::Idle => {}
        Standing::Looking => page["state"] = "looking".into(),
        Standing::LookFailed { why } => {
            page["state"] = "look_failed".into();
            page["why"] = why.as_str().into();
        }
        Standing::Review(_) => {}
        Standing::Working(_) => page["state"] = "working".into(),
        Standing::Failed { why, .. } => {
            page["state"] = "failed".into();
            page["why"] = why.as_str().into();
        }
        Standing::Done { work, offer } => {
            page["state"] = "done".into();
            let offer: Vec<Value> = (offer.iter())
                .map(|f| {
                    let home = crate::sys::fs::canonical(&work.plan.folder);
                    let home = home.as_deref().unwrap_or(&work.plan.folder);
                    let to = f.to.strip_prefix(home).unwrap_or(&f.to);
                    json!({ "to": to, "from": manage::shown(&f.from), "ticked": f.ticked })
                })
                .collect();
            page["offer"] = offer.into();
        }
    }
    if let Some(work) = work_of(&standing) {
        name.get_or_insert_with(|| work.plan.name.clone());
        let steps: Vec<Value> = (work.steps.iter())
            .map(|(step, done)| json!({ "text": step_words(step, work), "done": done }))
            .collect();
        page["steps"] = steps.into();
        page["folder"] = manage::shown(&work.plan.folder).into();
        page["wants_url"] = matches!(standing, Standing::Failed { .. } if wants_url(work)).into();
    }
    page["name"] = name.unwrap_or_else(|| id.to_owned()).into();
    page["project"] = projects::read_saved(id).is_ok().into();
    Reply::json(&page)
}

/// What the user changed on the review page.
pub(super) struct Edits {
    pub toml: String,
    pub agents: String,
    /// Each entry of the review's: committed.
    pub commit: Vec<bool>,
    pub author: Author,
    pub github: bool,
    /// Of the review's owners.
    pub owner: usize,
    pub github_name: String,
}

/// Start project `id`'s home setup as reviewed, with `edits`; a new
/// project is added to the list first, as a window adds it.
pub(super) fn start(id: &str, edits: Edits) -> Reply {
    let Standing::Review(review) = standing(id) else {
        return refused("Look at what the setup would do first".into());
    };
    let mut plan = review.plan.clone();
    for (entry, commit) in plan.entries.iter_mut().zip(&edits.commit) {
        entry.commit = *commit && !entry.repo;
    }
    plan.project_toml = edits.toml;
    plan.agents_md = edits.agents;
    plan.author = Author {
        name: edits.author.name.trim().to_owned(),
        email: edits.author.email.trim().to_owned(),
    };
    plan.github = match edits.github {
        false => None,
        true if !is_name(edits.github_name.trim()) => {
            return refused(
                "A GitHub repository's name has letters, digits, -, _ and . only".into(),
            );
        }
        true => match review.owners.get(edits.owner) {
            Some(owner) => Some(Github {
                owner: owner.clone(),
                name: edits.github_name.trim().to_owned(),
            }),
            None => return refused(NO_OWNERS.into()),
        },
    };
    if projects::read_saved(id).is_err() {
        if taken(&plan.name) {
            return refused(format!("There is a project called {} already", plan.name));
        }
        let save = Save {
            project: Box::new(manage::made(id.to_owned(), &plan.name, &plan.folder, None)),
            changed: Vec::new(),
            seen: None,
        };
        match flow_link::ask(crate::flow::ask::SaveProject { save }).map_err(String::from) {
            Ok(Kept::Saved) => {}
            Ok(Kept::Edited) => return refused("The project's file changed: look again".into()),
            Err(why) => return refused(format!("Couldn't add {}: {why}", plan.name)),
        }
    }
    match flow_link::ask(crate::flow::ask::HomeSetup {
        project: id.to_owned(),
        ask: Ask::Start {
            plan: Box::new(plan),
        },
    })
    .map_err(String::from) {
        Ok(()) => Reply::json(&json!({ "said": [] })),
        Err(why) => refused(why),
    }
}

/// Do `what` of project `id`'s home setup: go on from the step that failed
/// (`url`, a repository the user made in place of one gerdr couldn't),
/// copy the files `ticked` of those offered, dismiss it, or finish it.
pub(super) fn act(id: &str, what: &str, url: &str, ticked: &[bool]) -> Reply {
    let ask = match what {
        "continue" => Ask::Continue {
            url: Some(url.trim().to_owned()).filter(|u| !u.is_empty()),
        },
        "copy" => {
            let Standing::Done { offer, .. } = standing(id) else {
                return refused("There are no files to copy now".into());
            };
            let files = (offer.into_iter().zip(ticked))
                .filter(|(_, ticked)| **ticked)
                .map(|(file, _)| file)
                .collect();
            Ask::Copy { files }
        }
        "dismiss" => Ask::Dismiss,
        "finish" => return finish(id),
        _ => return Reply::error(400, "Bad request"),
    };
    match flow_link::ask(crate::flow::ask::HomeSetup { project: id.to_owned(), ask }).map_err(String::from) {
        Ok(()) => Reply::json(&json!({ "said": [] })),
        Err(why) => refused(why),
    }
}

/// The setup is done: the project takes the workspaces its shared file
/// lists, as a window opens them, and the setup is dismissed.
fn finish(id: &str) -> Reply {
    let Standing::Done { work, .. } = standing(id) else {
        return refused("The home isn't set up yet".into());
    };
    let home: PathBuf = crate::sys::fs::canonical(&work.plan.folder).unwrap_or(work.plan.folder);
    let file = match shared::read(&home) {
        Ok(file) => file,
        Err(why) => return refused(why),
    };
    let (project, seen) = match projects::read_saved(id) {
        Ok(read) => read,
        Err(why) => return refused(format!("Couldn't read the project: {why}")),
    };
    let mut fresh = manage::made(id.to_owned(), &project.name, &home, file.as_ref());
    let mut workspaces = project.workspaces.clone();
    for ws in fresh.workspaces.drain(..) {
        let real = |dir: &PathBuf| crate::sys::fs::canonical(dir).unwrap_or_else(|_| dir.clone());
        if !workspaces.iter().any(|w| real(&w.dir) == ws.dir) {
            let n = (1..).find(|n| !workspaces.iter().any(|w| w.id == format!("g{n}")));
            workspaces.push(manage::unopened(
                format!("g{}", n.unwrap_or_default()),
                &ws.dir,
            ));
        }
    }
    let mut project = project;
    project.workspaces = workspaces;
    let save = Save {
        project: Box::new(project),
        changed: vec!["workspaces".into()],
        seen: Some(seen),
    };
    match flow_link::ask(crate::flow::ask::SaveProject { save }).map_err(String::from) {
        Ok(Kept::Saved) => {}
        Ok(Kept::Edited) => return refused("The project's file changed: try again".into()),
        Err(why) => return refused(format!("Couldn't save the project: {why}")),
    }
    if let Err(why) = flow_link::ask(crate::flow::ask::HomeSetup { project: id.to_owned(), ask: Ask::Dismiss }).map_err(String::from) {
        return refused(why);
    }
    Reply::json(&json!({ "id": id, "said": [] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::home_setup::Plan;

    fn work(steps: Vec<(Step, bool)>) -> Work {
        Work {
            plan: Plan {
                name: "p".into(),
                folder: "/h".into(),
                repos: vec![RepoPlan {
                    folder: "api".into(),
                    from: RepoFrom::New { github: None },
                }],
                entries: Vec::new(),
                project_toml: String::new(),
                agents_md: String::new(),
                author: Author::default(),
                github: None,
            },
            add: false,
            steps,
        }
    }

    #[test]
    fn only_a_github_step_goes_on_from_an_address() {
        assert!(wants_url(&work(vec![
            (Step::Init, true),
            (Step::Github, false)
        ])));
        assert!(!wants_url(&work(vec![(Step::Init, false)])));
        assert!(!wants_url(&work(vec![(Step::Repo("api".into()), false)])));
    }
}
