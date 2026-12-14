//! What a home setup finds: the folder it can use, what else is in it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::steps::{self, AGENTS, CLAUDE, IGNORE, full_url, origin, public_url};
use super::{Author, Entry, Github, Plan, RepoFrom, RepoPlan, Review};
use crate::feature::{
    layout::{FEATURES_DIR, main_top},
    ship::run_gh,
};
use crate::git::runner;
use crate::projects::shared::{self, Shared, SharedWorkspace};
use crate::projects::{Kind, Project, VenvSetting, slugify};
use crate::sys::paths::folder_name;

/// What `Ask::Look` asks of project `id`.
pub(super) struct Look<'a> {
    pub id: &'a str,
    pub name: String,
    pub folder: Option<PathBuf>,
    pub repos: Option<Vec<RepoPlan>>,
    /// Where gerdr's files are.
    pub root: &'a Path,
    pub gh: &'a str,
    /// The agent CLIs of the user's settings.
    pub agents: &'a BTreeMap<String, String>,
}

/// The user's projects, read from disk; one that can't be read is left out.
pub(super) fn projects(root: &Path) -> Vec<Project> {
    let files = crate::projects::project_files(&crate::projects::projects_in(root));
    (files.unwrap_or_default().into_iter())
        .filter_map(|(id, path)| {
            (crate::projects::read_project(&id, &path))
                .inspect_err(|err| tracing::warn!("home setup: {}: {err}", path.display()))
                .ok()
        })
        .map(|(project, _)| project)
        .collect()
}

/// The folders `project`'s own workspaces are on.
fn dirs(project: &Project) -> Vec<PathBuf> {
    (project.workspaces.iter())
        .filter(|ws| !shared::is_side(ws, None) && ws.kind != Kind::Cursor)
        .map(|ws| {
            let dir = ws
                .dir
                .ancestors()
                .find_map(|up| (up.file_name()? == FEATURES_DIR).then(|| up.parent())?);
            real(dir.unwrap_or(&ws.dir))
        })
        .collect()
}

fn real(path: &Path) -> PathBuf {
    crate::sys::fs::canonical(path).unwrap_or_else(|_| path.to_owned())
}

/// Whether `dir` is too much to be a home: the user's whole home folder.
fn too_wide(dir: &Path) -> bool {
    dir.parent().is_none() || crate::home_dir().is_some_and(|home| real(&home) == dir)
}

/// The repositories `dirs` are in, or, with none, those right in them.
fn tops(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut tops: Vec<PathBuf> = (dirs.iter().filter_map(|d| main_top(d)))
        .filter(|top| !too_wide(top))
        .collect();
    if tops.is_empty() {
        let dirs = dirs.iter().filter(|d| !too_wide(d));
        tops = dirs.flat_map(|d| repos_in(d)).collect();
    }
    tops.sort();
    tops.dedup();
    tops
}

/// What is right in `folder` and is a repository or a worktree of one.
fn repos_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut repos: Vec<PathBuf> = (entries.filter_map(Result::ok))
        .filter(|e| e.file_name() != FEATURES_DIR)
        .map(|e| e.path())
        .filter(|path| path.join(".git").exists())
        .collect();
    repos.sort();
    repos
}

/// How much of a folder is looked through for a repository.
const LOOKED: usize = 50_000;

/// Whether `path` is or holds a repository, as far as can be told: one that
/// can't be read, or holds too much, counts as one.
pub(super) fn holds_repo(path: &Path) -> bool {
    fn look(path: &Path, left: &mut usize) -> bool {
        if path.join(".git").symlink_metadata().is_ok() {
            return true;
        }
        if path.is_symlink() || !path.is_dir() {
            return false;
        }
        // A bare one.
        if path.join("HEAD").is_file()
            && path.join("objects").is_dir()
            && path.join("refs").is_dir()
        {
            return true;
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            return true;
        };
        for entry in entries {
            let Some(less) = left.checked_sub(1) else {
                return true;
            };
            *left = less;
            let Ok(entry) = entry else {
                return true;
            };
            if entry.file_type().is_ok_and(|t| t.is_dir()) && look(&entry.path(), left) {
                return true;
            }
        }
        false
    }
    look(path, &mut LOOKED.clone())
}

/// What a setup would do.
pub(super) fn look(mut ask: Look) -> Result<Review, String> {
    let (gh, name) = (ask.gh, ask.name.trim().to_owned());
    if name.is_empty() {
        return Err("The project has no name".into());
    }
    let all = projects(ask.root);
    let project = all.iter().find(|p| p.id == ask.id);
    let tops = tops(&project.map(dirs).unwrap_or_default());
    let origins: Vec<String> = tops.iter().filter_map(|t| origin(t)).collect();
    // Theirs, when the project is not in the list yet.
    let others: Vec<PathBuf> = match project {
        Some(_) => Vec::new(),
        None => self::tops(&all.iter().flat_map(dirs).collect::<Vec<_>>()),
    };
    let mut notes = Vec::new();
    let owners = owners(gh, &mut notes);
    let theirs = origins.iter().filter_map(|url| github_owner(url));
    let owner = { theirs }
        .find(|owner| owners.contains(owner))
        .or_else(|| owners.first().cloned());
    // A new one's owner is the home's, until the user picks another.
    for repo in ask.repos.iter_mut().flatten() {
        if let RepoFrom::New { github: Some(new) } = &mut repo.from
            && new.owner.is_empty()
        {
            new.owner = owner.clone().ok_or_else(|| {
                format!(
                    "{}: untick {}'s GitHub repository, or sign gh in",
                    notes.join(". "),
                    repo.folder
                )
            })?;
        }
    }
    let asked = ask.repos.as_deref().unwrap_or_default();
    steps::repos_ok(asked)?;
    // The repositories in `folder` that aren't the project's.
    let foreign = |folder: &Path| -> Vec<String> {
        (repos_in(folder).iter())
            .filter(|path| {
                let top = main_top(path).unwrap_or_else(|| (*path).clone());
                let ours = match project {
                    Some(_) => {
                        tops.contains(&top) || origin(path).is_some_and(|o| origins.contains(&o))
                    }
                    None => !others.contains(&top),
                };
                !ours && !asked.iter().any(|r| r.folder == folder_name(path))
            })
            .map(|path| folder_name(path))
            .collect()
    };

    let slug = slugify(&name, &[]);
    let home_name = format!("{slug}-ai-setup");
    // The folder holding the most of the project's repositories.
    let held = |p: &Path| tops.iter().filter(|t| t.parent() == Some(p)).count();
    let parent = (tops.iter().rev().filter_map(|t| t.parent())).max_by_key(|p| held(p));
    let folder = match (ask.folder, parent) {
        (Some(folder), _) => folder,
        (None, None) => crate::home_dir().unwrap_or_default().join(&home_name),
        (None, Some(parent)) if too_wide(parent) => parent.join(&home_name),
        (None, Some(parent)) => match foreign(parent) {
            none if none.is_empty() => parent.to_owned(),
            foreign => {
                notes.push(format!(
                    "{} also holds repositories that aren't the project's ({}): the home gets a \
                     new folder, with fresh clones",
                    parent.display(),
                    foreign.join(", ")
                ));
                parent.join(&home_name)
            }
        },
    };
    steps::home_ok(&folder)?;
    let exists = folder.symlink_metadata().is_ok();
    if exists && !folder.is_dir() {
        return Err(format!("{} isn't a folder", folder.display()));
    }
    if folder.join(".git").exists() && runner::head_oid(&folder).is_some() {
        return Err(format!(
            "{} is a git repository already: the home is set up, or goes in another folder",
            folder.display()
        ));
    }
    let foreign = foreign(&folder);
    if !foreign.is_empty() {
        return Err(format!(
            "{} holds repositories that aren't the project's ({}): pick another folder",
            folder.display(),
            foreign.join(", ")
        ));
    }

    let here = |name: &str| {
        let path = folder.join(name);
        (!path.is_symlink() && path.join(".git").is_dir()).then(|| RepoFrom::Here {
            url: origin(&path).unwrap_or_default(),
        })
    };
    let mut repos = Vec::new();
    match ask.repos {
        Some(asked) => {
            for mut repo in asked {
                repo.from = match (here(&repo.folder), repo.from) {
                    (here, RepoFrom::Clone { url }) => {
                        let url = full_url(&url, gh);
                        match here {
                            Some(RepoFrom::Here { url: own }) if own == url => {
                                RepoFrom::Here { url }
                            }
                            _ => RepoFrom::Clone { url },
                        }
                    }
                    (Some(here), RepoFrom::Here { .. }) => here,
                    (None, RepoFrom::Here { url }) => {
                        let top = tops.iter().find(|t| folder_name(t) == repo.folder);
                        let url = top.and_then(|t| origin(t)).unwrap_or(url);
                        steps::url_ok(&url).map_err(|_| no_origin(&repo.folder))?;
                        RepoFrom::Clone { url }
                    }
                    (_, new) => new,
                };
                repos.push(repo);
            }
        }
        None => {
            let mut found = tops.clone();
            if project.is_none() {
                found = repos_in(&folder);
            }
            for top in found {
                let name = folder_name(&top);
                let from = match here(&name) {
                    Some(here) => here,
                    None => match origin(&top) {
                        Some(url) => {
                            if exists {
                                notes.push(format!("{name} is elsewhere: a fresh clone of it"));
                            }
                            RepoFrom::Clone { url }
                        }
                        None => {
                            notes.push(no_origin(&name));
                            continue;
                        }
                    },
                };
                let repo = RepoPlan { folder: name, from };
                repos.push(repo);
                if let Err(why) = steps::repos_ok(&repos) {
                    repos.pop();
                    notes.push(why);
                }
            }
        }
    }

    let entries = entries(&folder, &repos)?;
    let mut left_out = Vec::new();
    let mut project_toml = match steps::read(&folder.join(shared::FILE))? {
        Some(text) => {
            notes.push(format!("{} is there already: it is kept", shared::FILE));
            text
        }
        None => {
            // A fresh clone has the place in the new home its repository
            // has where it is now.
            let base = match parent {
                Some(parent) if real(&folder) != parent => parent.to_owned(),
                _ => real(&folder),
            };
            let (mut file, left) = export(project, &base, &repos, ask.agents);
            left_out = left;
            file.name = name.clone();
            file.repos = repo_urls(&repos, gh);
            shared::to_text(&file)?
        }
    };
    if repos.is_empty() {
        project_toml = mark_home(&project_toml)?;
    }
    let agents_md = match steps::read(&folder.join(AGENTS))? {
        Some(text) => text,
        None => agents_text(&name, &repos),
    };
    if folder.join(CLAUDE).symlink_metadata().is_ok() {
        notes.push(format!(
            "{CLAUDE} is there already: it is committed as it is"
        ));
    }

    let homes = crate::home_dir();
    let who = runner::guess_identity(&tops, homes.as_slice());
    let plan = Plan {
        name,
        repos,
        entries,
        project_toml,
        agents_md,
        author: Author {
            name: who.name,
            email: who.email,
        },
        github: owner.map(|owner| Github {
            owner,
            name: home_name,
        }),
        folder,
    };
    let ignore = steps::read(&plan.folder.join(IGNORE))?.unwrap_or_default();
    Ok(Review {
        gitignore: steps::gitignore(&ignore, &plan),
        plan,
        left_out,
        owners,
        notes,
    })
}

fn no_origin(name: &str) -> String {
    format!("{name} has no origin to clone it from: it is left out")
}

/// What is right in `folder` but for `repos` and what the setup writes.
fn entries(folder: &Path, repos: &[RepoPlan]) -> Result<Vec<Entry>, String> {
    let failed = |err| format!("Couldn't look in {}: {err}", folder.display());
    let read = match std::fs::read_dir(folder) {
        Ok(read) => read,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(failed(err)),
    };
    let mut entries = Vec::new();
    for entry in read {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if steps::written(&name)
            || steps::always_ignored(&name)
            || repos.iter().any(|r| r.folder == name)
        {
            continue;
        }
        entries.push(Entry {
            name,
            dir: entry.file_type().map_err(failed)?.is_dir(),
            commit: false,
            repo: holds_repo(&entry.path()),
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

/// The shared file of `project` whose home is `base`, holding `repos`, and
/// what it leaves out.
fn export(
    project: Option<&Project>,
    base: &Path,
    repos: &[RepoPlan],
    agents: &BTreeMap<String, String>,
) -> (Shared, Vec<String>) {
    let held = |dir: &Path| {
        let first = dir.components().next().map(|c| c.as_os_str().to_owned());
        repos
            .iter()
            .any(|r| first.as_deref() == Some(r.folder.as_ref()))
    };
    let mut out = shared::Export::default();
    if let Some(project) = project {
        let mut project = project.clone();
        for ws in &mut project.workspaces {
            ws.dir = real(&ws.dir);
        }
        out = shared::with_look(agents, true, |look| shared::export(&project, base, look));
        let (kept, rest): (Vec<_>, Vec<_>) = (out.shared.workspaces.into_iter())
            .partition(|ws| ws.dir == Path::new(".") || held(&ws.dir));
        out.shared.workspaces = kept;
        for ws in rest {
            let dir = ws.dir.display();
            (out.left_out).push(format!(
                "{}: {dir} isn't one of the home's repositories",
                ws.label
            ));
        }
    }
    let mut open = |label: &str, dir: &str| {
        let there = (out.shared.workspaces.iter()).any(|ws| ws.dir.starts_with(dir));
        if !there {
            out.shared.workspaces.push(SharedWorkspace {
                label: label.to_owned(),
                dir: dir.into(),
                kind: Kind::Project,
                venv: VenvSetting::Auto,
                // With no tab it would close as it opens.
                tabs: vec![shared::SharedTab {
                    label: None,
                    rows: vec![vec![shared::ZED.into()], vec![shared::SHELL.into()]],
                }],
            });
        }
    };
    if project.is_none() || repos.is_empty() {
        open("Home", ".");
    }
    for repo in repos {
        open(&repo.folder, &repo.folder);
    }
    (out.shared, out.left_out)
}

/// `repos` as the shared file lists them: those with a url.
fn repo_urls(repos: &[RepoPlan], gh: &str) -> Vec<shared::Repo> {
    (repos.iter())
        .filter_map(|repo| {
            let url = match &repo.from {
                RepoFrom::Here { url } | RepoFrom::Clone { url } => url.clone(),
                RepoFrom::New { github } => full_url(&steps::slug(github.as_ref()?), gh),
            };
            (!url.is_empty()).then(|| shared::Repo {
                folder: repo.folder.clone().into(),
                url: public_url(&url),
            })
        })
        .collect()
}

/// The shared file `text` saying it is of a home with no repository yet.
fn mark_home(text: &str) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|err| format!("{err}"))?;
    doc["home"] = toml_edit::value(true);
    Ok(doc.to_string())
}

fn agents_text(name: &str, repos: &[RepoPlan]) -> String {
    let mut text = format!(
        "# {name}\n\nThis is {name}'s home repository: what its repositories share, for people \
         and agents.\n"
    );
    if !repos.is_empty() {
        text.push_str(
            "\nEach folder below is a git repository of its own, with its own AGENTS.md if it \
             has one. This one ignores them.\n\n",
        );
        for repo in repos {
            text.push_str(&format!("- `{}/`\n", repo.folder));
        }
    }
    text
}

/// The GitHub owners the user can make repositories under, themselves
/// first; why there are none goes in `notes`.
fn owners(gh: &str, notes: &mut Vec<String>) -> Vec<String> {
    let ask = |what: &str, pick: &str| run_gh(gh, Path::new("/"), &["api", what, "--jq", pick]);
    let mut owners = Vec::new();
    for (what, pick) in [("user", ".login"), ("user/orgs", ".[].login")] {
        match ask(what, pick) {
            Ok(out) => {
                owners.extend(
                    out.lines()
                        .map(|l| l.trim().to_owned())
                        .filter(|l| !l.is_empty()),
                );
            }
            Err(why) => {
                notes.push(format!("GitHub couldn't be asked: {why}"));
                break;
            }
        }
    }
    owners
}

/// Whose repository `url` is on GitHub.
fn github_owner(url: &str) -> Option<String> {
    let (_, path) = url.split_once("github.com")?;
    let (owner, _) = path.strip_prefix([':', '/'])?.split_once('/')?;
    Some(owner.to_owned())
}
