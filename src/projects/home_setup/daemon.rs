//! The flow daemon's side of home setup: it does the work, and keeps and
//! sends where it stands.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use super::steps::{self, Shown};
use super::{Ask, Author, CopyFile, Plan, RepoFrom, Standing, Step, Work, found};
use crate::agents::integrations::by_command;
use crate::feature::agents::with_prompt;
use crate::flow::{Daemon, Level, Reply};
use crate::projects::{settings, shared, valid_id, write_atomic};

/// What the agent drafting a home's files is told.
const DRAFT: &str = "Draft this home repository's files: read the repositories in this folder, \
then improve AGENTS.md and .gerdr/project.toml here. AGENTS.md is what an agent should know to \
work across them: what each is for, how they fit together, how to run and test the whole. Do not \
repeat what a repository's own AGENTS.md says; point to it. Do not copy secrets, tokens or \
environment values anywhere, and do not open .env files. Keep project.toml's format. Do not \
commit: the user reviews and commits.";

/// The home setups the daemon holds.
pub(crate) struct Homes {
    /// The daemon, for the threads its work is on.
    pub daemon: Weak<Mutex<Daemon>>,
    /// By project, of those at work or whose file couldn't be saved: the
    /// others are read again each time, as a project's id can change.
    standing: BTreeMap<String, Standing>,
    /// The projects with work on a thread.
    at_work: BTreeSet<String>,
    /// The `gh` run.
    gh: String,
}

impl Default for Homes {
    fn default() -> Self {
        Self {
            daemon: Weak::new(),
            standing: BTreeMap::new(),
            at_work: BTreeSet::new(),
            // A test that names none never runs the user's.
            gh: if cfg!(test) { "no-gh-in-tests" } else { "gh" }.into(),
        }
    }
}

impl Homes {
    /// Whether any is at work.
    pub fn busy(&self) -> bool {
        !self.at_work.is_empty()
    }
}

/// Where project `project`'s standing is kept, under data folder `root`.
pub(crate) fn path(root: &Path, project: &str) -> PathBuf {
    root.join("home-setup").join(format!("{project}.json"))
}

/// Whether the standing kept at `path` says it is at work.
pub(super) fn says_at_work(path: &Path) -> bool {
    let standing = std::fs::read(path).ok();
    let standing = standing.and_then(|raw| serde_json::from_slice(&raw).ok());
    matches!(standing, Some(Standing::Working(_) | Standing::Looking))
}

/// Keep `standing` at `path`.
fn keep(path: &Path, standing: &Standing) -> std::io::Result<()> {
    match standing {
        Standing::Idle => match std::fs::remove_file(path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        },
        standing => serde_json::to_vec_pretty(standing)
            .map_err(Into::into)
            .and_then(|json| write_atomic(path, &json)),
    }
}

/// The standing kept at `path`, with none of its work running: one that
/// says it is at work was cut off, and is kept so.
fn kept(path: &Path) -> Standing {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Standing::Idle,
        Err(err) => {
            tracing::warn!("home setup: {}: {err}", path.display());
            return Standing::Idle;
        }
    };
    let ended = match serde_json::from_slice(&raw) {
        Ok(Standing::Working(work)) => Standing::Failed {
            work,
            why: "The flow daemon stopped in the middle".into(),
        },
        Ok(Standing::Looking) => Standing::Idle,
        Ok(standing) => return standing,
        Err(err) => {
            tracing::warn!("home setup: {}: {err}", path.display());
            return Standing::Idle;
        }
    };
    if let Err(err) = keep(path, &ended) {
        tracing::warn!("home setup: keeping {}: {err}", path.display());
    }
    ended
}

/// What the daemon answers of a home setup: `done`'s value, or refused and
/// why.
fn answered(done: Result<serde_json::Value, String>) -> Reply {
    match done {
        Ok(value) => Reply::Done {
            value,
            said: Vec::new(),
            changed: Vec::new(),
        },
        Err(why) => Reply::Refused {
            why,
            level: Level::Warning,
        },
    }
}

impl Daemon {
    /// Do `ask` for project `project`'s home setup.
    pub(crate) fn home_setup(&mut self, project: &str, ask: Ask) -> Reply {
        answered((self.home_ask(project, ask)).map(|()| serde_json::Value::Null))
    }

    /// Start the agent CLI `agent` drafting project `project`'s home files,
    /// as `Request::HomeDraft` asks: its pane.
    pub(crate) fn draft_home(&mut self, project: &str, agent: &str) -> Reply {
        answered(self.home_draft(project, agent).map(Into::into))
    }

    /// Start the agent CLI `command` in project `project`'s home, set up, to
    /// draft its files: its pane.
    fn home_draft(&mut self, project: &str, command: &str) -> Result<String, String> {
        if !valid_id(project) {
            return Err(format!("{project:?} isn't a valid project id"));
        }
        let Standing::Done { work, .. } = self.home_standing(project) else {
            return Err("The home isn't set up yet".into());
        };
        let engine = self.engine();
        // It comes from a client: only one of the agents installed.
        let mut installed = engine.view.cli_agents.iter();
        let Some(agent) = installed.find(|a| a.command == command).cloned() else {
            return Err(format!("{command:?} is no agent installed here"));
        };
        // Another may read a bare argument as something else.
        if !by_command(&agent.command).adds_dirs() {
            return Err(format!("{} can't be told what to do", agent.name));
        }
        let home = work.plan.folder.as_path();
        let title = match work.plan.name.is_empty() {
            true => project,
            false => &work.plan.name,
        };
        let line = with_prompt(&agent.command, DRAFT);
        let tab = format!("{} draft", agent.name);
        (engine.open_tab((project, home, title), &tab, home, &line))
            .inspect_err(|why| tracing::warn!("home setup of {project}: no draft: {why}"))
            .map_err(|why| format!("Couldn't open a tab for {}: {why}", agent.name))
    }

    fn home_ask(&mut self, project: &str, ask: Ask) -> Result<(), String> {
        if !valid_id(project) {
            return Err(format!("{project:?} isn't a valid project id"));
        }
        let now = self.home_standing(project);
        if ask == Ask::Standing {
            self.home_tell(project, now);
            return Ok(());
        }
        if self.homes().at_work.contains(project) {
            return Err("This project's home setup is still at work".into());
        }
        match ask {
            // Answered by `home_setup`.
            Ask::Standing => {}
            Ask::Look {
                name,
                folder,
                repos,
            } => {
                let job = move |w: &Worker| w.look(name, folder, repos);
                self.home_work(project, Standing::Looking, job)?;
            }
            Ask::Start { plan } => {
                let Standing::Review(review) = now else {
                    return Err("Look at what the setup would do first".into());
                };
                if review.plan.folder != plan.folder {
                    return Err("That isn't the folder reviewed: look at it first".into());
                }
                steps::check(&plan)?;
                let work = Work {
                    steps: steps::of(&plan),
                    plan: *plan,
                    add: false,
                };
                let shown = Shown {
                    agents_md: review.plan.agents_md,
                    project_toml: review.plan.project_toml,
                };
                let start = Standing::Working(work.clone());
                let job = move |w: &Worker| {
                    let mut work = work;
                    match steps::with_new_urls(&work.plan, &w.gh) {
                        Ok(text) => work.plan.project_toml = text,
                        Err(why) => return Standing::Failed { work, why },
                    }
                    w.run(work, Some(shown), None)
                };
                self.home_work(project, start, job)?;
            }
            Ask::Continue { url } => {
                let Standing::Failed { work, .. } = now else {
                    return Err("Nothing failed to go on with".into());
                };
                let url = (url.map(|u| u.trim().to_owned())).filter(|u| !u.is_empty());
                url.as_deref().map_or(Ok(()), steps::url_ok)?;
                // Files edited since are written over only once that was said.
                let next = work.steps.iter().find(|(_, done)| !done);
                let said = matches!(next, Some((Step::Files, _)));
                let shown = (!said).then(|| Shown {
                    agents_md: work.plan.agents_md.clone(),
                    project_toml: work.plan.project_toml.clone(),
                });
                let start = Standing::Working(work.clone());
                let job = move |w: &Worker| w.run(work, shown, url);
                self.home_work(project, start, job)?;
            }
            Ask::Add { home, repo } => {
                // A failed add is of no more use than its folder.
                not_failed(&now)?;
                home_there(&home)?;
                let repos = vec![repo];
                steps::repos_ok(&repos)?;
                let plan = Plan {
                    repos,
                    ..plan_of(home)
                };
                let work = Work {
                    steps: vec![
                        (Step::Repo(plan.repos[0].folder.clone()), false),
                        (Step::Files, false),
                    ],
                    plan,
                    add: true,
                };
                let start = Standing::Working(work.clone());
                let job = move |w: &Worker| w.run(work, None, None);
                self.home_work(project, start, job)?;
            }
            Ask::CopyOffer { home } => {
                if now != Standing::Idle {
                    tracing::info!("home setup of {project}: one stands, no copy is offered");
                    return Ok(());
                }
                home_there(&home)?;
                let work = Work {
                    plan: plan_of(home),
                    add: true,
                    steps: Vec::new(),
                };
                let job = move |w: &Worker| match w.offer(&work) {
                    offer if offer.is_empty() => Standing::Idle,
                    offer => Standing::Done { work, offer },
                };
                self.home_work(project, Standing::Looking, job)?;
            }
            Ask::Copy { files } => {
                let Standing::Done { work, offer } = now else {
                    return Err("Nothing is offered to copy".into());
                };
                let offered =
                    |f: &CopyFile| offer.iter().any(|o| (&o.from, &o.to) == (&f.from, &f.to));
                if !files.iter().all(offered) {
                    return Err("That file isn't one offered to copy".into());
                }
                let start = Standing::Working(work.clone());
                let job = move |_: &Worker| match super::copy::copy(&files) {
                    Ok(()) => Standing::Done {
                        work,
                        offer: Vec::new(),
                    },
                    Err(why) => Standing::Failed { work, why },
                };
                self.home_work(project, start, job)?;
            }
            Ask::Dismiss => self.home_stands(project, Standing::Idle),
        }
        Ok(())
    }

    /// Where project `project`'s home setup stands.
    fn home_standing(&mut self, project: &str) -> Standing {
        if let Some(standing) = self.homes().standing.get(project) {
            return standing.clone();
        }
        kept(&path(&self.data_root(), project))
    }

    /// Project `project`'s home setup stands at `standing` now: kept, and
    /// sent to every client.
    fn home_stands(&mut self, project: &str, standing: Standing) {
        let path = path(&self.data_root(), project);
        let saved = keep(&path, &standing);
        if let Err(err) = &saved {
            tracing::warn!("home setup: keeping {}: {err}", path.display());
        }
        let homes = self.homes();
        if saved.is_err() || homes.at_work.contains(project) {
            homes.standing.insert(project.to_owned(), standing.clone());
        } else {
            homes.standing.remove(project);
        }
        self.home_tell(project, standing);
    }

    fn home_tell(&mut self, project: &str, standing: Standing) {
        self.tell_everyone(Reply::HomeSetup {
            project: project.to_owned(),
            standing: Box::new(standing),
        });
    }

    /// Have `job` done for project `project` on a thread, standing at
    /// `start` until it ends at what `job` says.
    fn home_work(
        &mut self,
        project: &str,
        start: Standing,
        job: impl FnOnce(&Worker) -> Standing + Send + 'static,
    ) -> Result<(), String> {
        let daemon = (self.homes().daemon.upgrade()).ok_or("The flow daemon isn't up yet")?;
        let worker = Worker {
            daemon,
            project: project.to_owned(),
            root: self.data_root(),
            of_test: self.of_test(),
            gh: self.homes().gh.clone(),
        };
        std::thread::Builder::new()
            .name("home setup".into())
            .spawn(move || {
                let end = job(&worker);
                if let Standing::Failed { why, .. } | Standing::LookFailed { why } = &end {
                    tracing::warn!("home setup of {}: {why}", worker.project);
                }
                worker.with(|daemon| {
                    daemon.homes().at_work.remove(&worker.project);
                    daemon.home_stands(&worker.project, end);
                });
            })
            .map_err(|err| format!("Couldn't start the work: {err}"))?;
        // The thread waits for the daemon, which is held here.
        self.homes().at_work.insert(project.to_owned());
        self.home_stands(project, start);
        Ok(())
    }

    /// Make shared file `text` project `project`'s settings, as taken.
    fn home_settings(&mut self, project: &str, text: &str) -> Result<(), String> {
        let file = shared::parse(text).map_err(|why| format!("{}: {why}", shared::FILE))?;
        let mut held = settings::held(&self.data_root(), project)
            .map_err(|why| format!("Couldn't read the project's settings: {why}"))?;
        held.before_start = file.before_start.clone();
        held.after_stop = file.after_stop.clone();
        held.tickets = file.tickets.clone();
        file.workflow.apply(&mut held.workflow);
        held.shared_base = Some(Box::new(file));
        match self.set_settings(project, held, None) {
            Reply::Error { why } => Err(why),
            _ => Ok(()),
        }
    }
}

/// Refused over a set up that can still go on.
fn not_failed(now: &Standing) -> Result<(), String> {
    match now {
        Standing::Failed { work, .. } if !work.add => {
            Err("The home's set up isn't done: go on with it, or dismiss it, first".into())
        }
        _ => Ok(()),
    }
}

fn home_there(home: &Path) -> Result<(), String> {
    steps::home_ok(home)?;
    match home.join(".git").exists() {
        true => Ok(()),
        false => Err(format!("{} isn't a home repository", home.display())),
    }
}

/// A plan that says no more than home `home`.
fn plan_of(home: PathBuf) -> Plan {
    Plan {
        name: String::new(),
        folder: home,
        repos: Vec::new(),
        entries: Vec::new(),
        project_toml: String::new(),
        agents_md: String::new(),
        author: Author::default(),
        github: None,
    }
}

/// A thread's work for a project.
struct Worker {
    daemon: Arc<Mutex<Daemon>>,
    project: String,
    root: PathBuf,
    of_test: bool,
    gh: String,
}

impl Worker {
    /// Do `f` in the daemon.
    fn with<R>(&self, f: impl FnOnce(&mut Daemon) -> R) -> R {
        f(&mut self.daemon.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn look(
        &self,
        name: String,
        folder: Option<PathBuf>,
        repos: Option<Vec<super::RepoPlan>>,
    ) -> Standing {
        let agents = match self.of_test {
            true => BTreeMap::new(),
            false => crate::config::load().agents,
        };
        let look = found::Look {
            id: &self.project,
            name,
            folder,
            repos,
            root: &self.root,
            gh: &self.gh,
            agents: &agents,
        };
        match found::look(look) {
            Ok(review) => Standing::Review(Box::new(review)),
            Err(why) => Standing::LookFailed { why },
        }
    }

    /// Do the steps of `work` not done yet: each kept as done before the
    /// next. `url`: pushed to in place of what gerdr couldn't make.
    fn run(&self, mut work: Work, shown: Option<Shown>, url: Option<String>) -> Standing {
        if let Some(url) = url {
            if let Err(why) = steps::take_url(&mut work, &url) {
                return Standing::Failed { work, why };
            }
            self.with(|d| d.home_stands(&self.project, Standing::Working(work.clone())));
        }
        while let Some(at) = work.steps.iter().position(|(_, done)| !done) {
            let did = match &work.steps[at].0 {
                Step::Settings => {
                    self.with(|d| d.home_settings(&self.project, &work.plan.project_toml))
                }
                step => steps::run(&work, step, &self.gh, shown.as_ref()),
            };
            if let Err(why) = did {
                return Standing::Failed { work, why };
            }
            work.steps[at].1 = true;
            self.with(|d| d.home_stands(&self.project, Standing::Working(work.clone())));
        }
        if work.add {
            self.with(|d| d.link_new_repos(&self.project));
        }
        let cloned = (work.plan.repos.iter()).any(|r| matches!(r.from, RepoFrom::Clone { .. }));
        let offer = match cloned || work.steps.is_empty() {
            true => self.offer(&work),
            false => Vec::new(),
        };
        Standing::Done { work, offer }
    }

    /// The files to copy into the fresh clones of `work`'s home.
    fn offer(&self, work: &Work) -> Vec<CopyFile> {
        let mut projects = found::projects(&self.root);
        // This project's own are looked in first.
        projects.sort_by_key(|p| p.id != self.project);
        let checkouts: Vec<PathBuf> = (projects.into_iter())
            .flat_map(|p| p.workspaces)
            .map(|ws| ws.dir)
            .collect();
        super::copy::offer(&work.plan.folder, &checkouts)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::git::runner::{self, Reach};
    use crate::projects::fixtures::TempDir;
    use crate::projects::home_setup::{Github, RepoPlan, Review};
    use crate::sys::ipc::Stream;

    fn git(dir: &Path, args: &[&str]) -> String {
        runner::run(dir, args, Reach::Local).unwrap()
    }

    /// A repository at `at` with a commit, and a bare `origin` of it.
    fn repo(tmp: &TempDir, at: &Path) -> String {
        let bare = tmp.0.join("origins").join(at.file_name().unwrap());
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        std::fs::create_dir_all(at).unwrap();
        git(at, &["init", "-q", "-b", "main"]);
        git(at, &["config", "user.name", "Ann"]);
        git(at, &["config", "user.email", "ann@example.test"]);
        git(at, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let url = bare.to_string_lossy().into_owned();
        git(at, &["remote", "add", "origin", &url]);
        git(at, &["push", "-q", "origin", "main"]);
        url
    }

    /// GitHub's repository `slug`, as the fake gh makes it.
    fn on_github(tmp: &TempDir, slug: &str) -> PathBuf {
        tmp.0.join("github").join(format!("{slug}.git"))
    }

    fn make_on_github(tmp: &TempDir, slug: &str) -> PathBuf {
        let bare = on_github(tmp, slug);
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        bare
    }

    /// The files at `rev` of the repository in `dir`; none without it.
    fn files_at(dir: &Path, rev: &str) -> Option<Vec<String>> {
        let out = runner::read(dir, &["ls-tree", "-r", "--name-only", rev])?;
        Some(out.lines().map(str::to_owned).collect())
    }

    #[cfg(unix)]
    /// A daemon under `tmp` with project `shop`, its workspaces on `dirs`.
    fn daemon(tmp: &TempDir, dirs: &[&Path]) -> (Arc<Mutex<Daemon>>, Stream) {
        let workspaces: Vec<serde_json::Value> = (dirs.iter())
            .map(|dir| {
                let label = dir.file_name().unwrap().to_string_lossy();
                serde_json::json!({ "label": label, "kind": "project", "dir": dir })
            })
            .collect();
        let project = serde_json::json!({
            "id": "shop", "name": "Shop", "session": "gerdr-shop", "created": 0,
            "last_used": 0, "before_start": "make up", "workspaces": workspaces,
        });
        let root = tmp.0.join("data");
        std::fs::create_dir_all(root.join("projects")).unwrap();
        std::fs::write(root.join("projects/shop.json"), project.to_string()).unwrap();
        let gh = tmp.0.join("gh");
        let script = format!(
            r#"#!/bin/sh
echo "$@" >> "{dir}/gh.log"
case "$1 $2" in
"api user") echo me ;;
"api user/orgs") echo org ;;
"repo create")
	[ "$4" = --private ] || exit 1
	[ -e "{dir}/refuse" ] && {{ echo "GraphQL: not allowed" >&2; exit 1; }}
	at="{dir}/github/$3.git"
	[ -e "$at" ] && {{ echo "GraphQL: Name already exists on this account" >&2; exit 1; }}
	mkdir -p "$at" && git init -q --bare -b main "$at" && echo "$at" ;;
esac
"#,
            dir = tmp.0.display()
        );
        std::fs::write(&gh, script).unwrap();
        std::fs::set_permissions(&gh, PermissionsExt::from_mode(0o755)).unwrap();
        let (mut daemon, said) = Daemon::in_test(root);
        daemon.homes().gh = gh.to_string_lossy().into_owned();
        let daemon = Arc::new(Mutex::new(daemon));
        daemon.lock().unwrap().homes().daemon = Arc::downgrade(&daemon);
        (daemon, said)
    }

    /// What `ask` comes to.
    fn ask(daemon: &Mutex<Daemon>, ask: Ask) -> Result<Standing, String> {
        match daemon.lock().unwrap().home_setup("shop", ask) {
            Reply::Done { .. } => {}
            Reply::Refused { why, .. } => return Err(why),
            other => panic!("{other:?}"),
        }
        let since = Instant::now();
        loop {
            let mut held = daemon.lock().unwrap();
            if !held.homes().busy() {
                return Ok(held.home_standing("shop"));
            }
            drop(held);
            assert!(since.elapsed() < Duration::from_secs(60), "still at work");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn look(daemon: &Mutex<Daemon>, folder: Option<&Path>, repos: Option<Vec<RepoPlan>>) -> Review {
        let look = Ask::Look {
            name: "Shop".into(),
            folder: folder.map(Path::to_owned),
            repos,
        };
        match ask(daemon, look).unwrap() {
            Standing::Review(review) => *review,
            other => panic!("{other:?}"),
        }
    }

    fn start(daemon: &Mutex<Daemon>, plan: Plan) -> Standing {
        let plan = Box::new(plan);
        ask(daemon, Ask::Start { plan }).unwrap()
    }

    fn go_on(daemon: &Mutex<Daemon>, url: Option<&Path>) -> Standing {
        let url = url.map(|u| u.to_string_lossy().into_owned());
        ask(daemon, Ask::Continue { url }).unwrap()
    }

    fn failed(standing: Standing) -> (Work, String) {
        match standing {
            Standing::Failed { work, why } => (work, why),
            other => panic!("{other:?}"),
        }
    }

    fn done(standing: &Standing) {
        let Standing::Done { work, .. } = standing else {
            panic!("{standing:?}");
        };
        assert!(work.steps.iter().all(|(_, done)| *done));
    }

    #[cfg(unix)]
    #[test]
    fn a_home_is_set_up_in_place_with_nothing_private_in_it() {
        let tmp = TempDir::new();
        let work = tmp.0.join("work");
        let (api, web) = (work.join("api"), work.join("web"));
        let url = repo(&tmp, &api);
        repo(&tmp, &web);
        for (file, text) in [
            ("Timesheets/may.ods", "hours"),
            ("docs/notes.md", "notes"),
            ("docs/.env.local", "SECRET=1"),
            (".env", "SECRET=1"),
            ("old/inner/.git/HEAD", "ref: refs/heads/main"),
            ("secret.txt", "secret"),
        ] {
            let path = work.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let (daemon, said) = daemon(&tmp, &[&api, &web]);
        daemon.lock().unwrap().show_in_test("shop");

        let Review {
            mut plan,
            gitignore,
            owners,
            ..
        } = look(&daemon, None, None);
        assert_eq!(plan.folder, work);
        assert_eq!(owners, ["me", "org"]);
        assert_eq!(plan.author.email, "ann@example.test");
        let here = RepoFrom::Here { url: url.clone() };
        assert_eq!(plan.repos[0].from, here);
        let entries: Vec<(&str, bool)> = (plan.entries.iter())
            .map(|e| (e.name.as_str(), e.repo))
            .collect();
        let found = [
            ("Timesheets", false),
            ("docs", false),
            ("old", true),
            ("secret.txt", false),
        ];
        assert_eq!(entries, found);
        assert!(plan.entries.iter().all(|e| !e.commit));
        assert!(gitignore.contains("/api/\n/web/\n"), "{gitignore}");
        let file = shared::parse(&plan.project_toml).unwrap();
        assert_eq!(file.repos[0].url, url);
        assert_eq!(file.workspaces[1].dir, Path::new("web"));
        let home = Github {
            owner: "me".into(),
            name: "shop-ai-setup".into(),
        };
        assert_eq!(plan.github, Some(home));
        // A folder holding a repository can't be ticked.
        let mut bad = plan.clone();
        bad.entries[2].commit = true;
        let bad = Ask::Start {
            plan: Box::new(bad),
        };
        assert!(ask(&daemon, bad).is_err());

        plan.entries[1].commit = true;
        plan.project_toml = plan.project_toml.replace("make up", "make all");
        done(&start(&daemon, plan));
        let committed = [
            ".gerdr/project.toml",
            ".gitignore",
            "AGENTS.md",
            "CLAUDE.md",
            "docs/notes.md",
        ];
        assert_eq!(files_at(&work, "HEAD").unwrap(), committed);
        let pushed = on_github(&tmp, "me/shop-ai-setup");
        assert_eq!(files_at(&pushed, "main").unwrap(), committed);
        assert_eq!(git(&work, &["status", "--porcelain"]), "");
        let log = std::fs::read_to_string(tmp.0.join("gh.log")).unwrap();
        assert!(log.contains("repo create me/shop-ai-setup --private"));
        assert_eq!(
            runner::read(&work, &["config", "--local", "user.email"]).unwrap(),
            "ann@example.test\n"
        );
        // The edited file is what the project runs by, and it was told.
        let root = tmp.0.join("data");
        let settings = settings::read(&root, "shop").unwrap().unwrap();
        assert_eq!(settings.before_start, "make all");
        assert_eq!(settings.shared_base.unwrap().before_start, "make all");
        assert!(path(&root, "shop").exists());
        ask(&daemon, Ask::Dismiss).unwrap();
        assert!(!path(&root, "shop").exists());

        drop(daemon);
        let (mut working, mut told) = (0, 0);
        for line in BufReader::new(said).lines() {
            match serde_json::from_str(&line.unwrap()).unwrap() {
                Reply::HomeSetup { project, standing } => {
                    assert_eq!(project, "shop");
                    working += usize::from(matches!(*standing, Standing::Working(_)));
                }
                Reply::Settings { .. } => told += 1,
                _ => {}
            }
        }
        assert_eq!((working, told), (9, 1));
        // Now it is set up, it isn't again.
        let (daemon, _said) = self::daemon(&tmp, &[&api, &web]);
        let again = Ask::Look {
            name: "Shop".into(),
            folder: Some(work),
            repos: None,
        };
        let again = ask(&daemon, again).unwrap();
        assert!(matches!(again, Standing::LookFailed { .. }), "{again:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_shared_with_other_repositories_gets_fresh_clones_beside() {
        let tmp = TempDir::new();
        let work = tmp.0.join("work");
        let (api, other) = (work.join("api"), work.join("other"));
        let url = repo(&tmp, &api);
        repo(&tmp, &other);
        std::fs::write(api.join("mine"), "not committed").unwrap();
        let (daemon, _said) = daemon(&tmp, &[&api]);
        let review = look(&daemon, None, None);
        let home = work.join("shop-ai-setup");
        assert_eq!(review.plan.folder, home);
        assert!(review.notes[0].contains("(other)"), "{:?}", review.notes);
        let file = shared::parse(&review.plan.project_toml).unwrap();
        assert_eq!(file.workspaces[0].dir, Path::new("api"));
        let mut repos = review.plan.repos;
        assert_eq!(repos[0].from, RepoFrom::Clone { url });
        // That folder itself isn't one to use.
        let asked = Ask::Look {
            name: "Shop".into(),
            folder: Some(work.clone()),
            repos: None,
        };
        let refused = ask(&daemon, asked).unwrap();
        assert!(matches!(refused, Standing::LookFailed { .. }));

        // With a new one beside.
        let new = |folder: &str, github| RepoPlan {
            folder: folder.into(),
            from: RepoFrom::New { github },
        };
        // Under the home's owner, then the one the user picks.
        let lib = |owner: &str| {
            let (owner, name) = (owner.into(), "lib".into());
            new("lib", Some(Github { owner, name }))
        };
        repos.extend([lib(""), new("local", None)]);
        let mut plan = look(&daemon, None, Some(repos)).plan;
        let at = plan.repos.iter().position(|r| r.folder == "lib").unwrap();
        assert_eq!(plan.repos[at], lib("me"));
        assert!(plan.project_toml.contains("me/lib.git"));
        plan.repos[at] = lib("org");
        done(&start(&daemon, plan));
        assert!(home.join("api/.git").is_dir());
        let toml = std::fs::read_to_string(home.join(shared::FILE)).unwrap();
        assert!(toml.contains("org/lib.git") && !toml.contains("me/lib.git"));
        assert_eq!(
            files_at(&home.join("local"), "HEAD").unwrap(),
            ["README.md"]
        );
        assert_eq!(
            files_at(&on_github(&tmp, "org/lib"), "main").unwrap(),
            ["README.md"]
        );
        assert!(
            !files_at(&home, "HEAD")
                .unwrap()
                .iter()
                .any(|f| f.contains("api"))
        );
        assert!(api.join("mine").exists() && !home.join("api/mine").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_github_repository_there_already_is_never_pushed_to() {
        let tmp = TempDir::new();
        let api = tmp.0.join("work/api");
        repo(&tmp, &api);
        let theirs = make_on_github(&tmp, "me/shop-ai-setup");
        let (daemon, _said) = daemon(&tmp, &[&api]);
        let plan = look(&daemon, None, None).plan;
        let (work, why) = failed(start(&daemon, plan));
        assert!(why.contains("already exists"), "{why}");
        // What doesn't need GitHub is done: the home stays, local.
        let left: Vec<&Step> = (work.steps.iter())
            .filter_map(|(s, d)| (!d).then_some(s))
            .collect();
        assert_eq!(left, [&Step::Github, &Step::Push]);
        // Nor with an origin on it that gerdr didn't put there.
        let home = &work.plan.folder;
        git(home, &["remote", "add", "origin", theirs.to_str().unwrap()]);
        failed(go_on(&daemon, None));
        assert_eq!(files_at(&theirs, "main"), None);
        // One the user made is.
        let own = make_on_github(&tmp, "me/own");
        done(&go_on(&daemon, Some(&own)));
        assert!(files_at(&own, "main").is_some());
        assert_eq!(files_at(&theirs, "main"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_new_repository_github_refuses_goes_on_with_a_url() {
        let tmp = TempDir::new();
        let api = tmp.0.join("work/api");
        repo(&tmp, &api);
        std::fs::write(tmp.0.join("refuse"), "").unwrap();
        let (daemon, _said) = daemon(&tmp, &[&api]);
        let mut repos = look(&daemon, None, None).plan.repos;
        repos.push(RepoPlan {
            folder: "lib".into(),
            from: RepoFrom::New {
                github: Some(Github {
                    owner: "me".into(),
                    name: "lib".into(),
                }),
            },
        });
        let mut plan = look(&daemon, None, Some(repos)).plan;
        plan.github = None;
        let home = plan.folder.clone();
        let (_, why) = failed(start(&daemon, plan));
        assert!(why.contains("not allowed"), "{why}");
        let own = make_on_github(&tmp, "me/own");
        done(&go_on(&daemon, Some(&own)));
        assert_eq!(files_at(&own, "main").unwrap(), ["README.md"]);
        let file = shared::read(&home).unwrap().unwrap();
        let lib = file
            .repos
            .iter()
            .find(|r| r.folder == Path::new("lib"))
            .unwrap();
        assert_eq!(Path::new(&lib.url), own);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_step_goes_on_after_the_daemon_restarts() {
        let tmp = TempDir::new();
        let api = tmp.0.join("work/api");
        repo(&tmp, &api);
        let gone = tmp.0.join("origins/later");
        let (first, _said) = daemon(&tmp, &[&api]);
        let mut repos = look(&first, None, None).plan.repos;
        repos.push(RepoPlan {
            folder: "later".into(),
            from: RepoFrom::Clone {
                url: gone.to_string_lossy().into_owned(),
            },
        });
        let plan = look(&first, None, Some(repos)).plan;
        let home = plan.folder.clone();
        let (work, _) = failed(start(&first, plan));
        assert!(!home.join("later").exists());
        // Killed while it clones: what is half there is gerdr's own.
        std::fs::create_dir_all(home.join(".git/gerdr-setup/1/later/.git")).unwrap();
        let kept = path(&tmp.0.join("data"), "shop");
        std::fs::write(&kept, serde_json::to_vec(&Standing::Working(work)).unwrap()).unwrap();
        drop(first);

        let (again, _said) = daemon(&tmp, &[&api]);
        let (work, why) = failed(ask(&again, Ask::Standing).unwrap());
        assert!(why.contains("stopped in the middle"), "{why}");
        assert!(work.steps[0].1);
        let old = tmp.0.join("elsewhere/later");
        repo(&tmp, &old);
        // Edited while it waited: said once before it is written over.
        std::fs::write(home.join("AGENTS.md"), "mine").unwrap();
        let (_, why) = failed(go_on(&again, None));
        assert!(why.contains("changed since"), "{why}");
        assert_eq!(std::fs::read(home.join("AGENTS.md")).unwrap(), b"mine");
        done(&go_on(&again, None));
        assert!(home.join("later/.git").is_dir());
        assert!(!home.join(".git/gerdr-setup").exists());
        assert!(files_at(&on_github(&tmp, "me/shop-ai-setup"), "main").is_some());
        // Cut off while it looked: nothing to go on with.
        std::fs::write(&kept, serde_json::to_vec(&Standing::Looking).unwrap()).unwrap();
        let (third, _said) = daemon(&tmp, &[&api]);
        assert_eq!(ask(&third, Ask::Standing).unwrap(), Standing::Idle);
    }

    #[cfg(unix)]
    #[test]
    fn each_step_done_again_changes_nothing() {
        let tmp = TempDir::new();
        let api = tmp.0.join("work/api");
        repo(&tmp, &api);
        let (daemon, _said) = daemon(&tmp, &[&api]);
        let plan = look(&daemon, None, None).plan;
        let home = plan.folder.clone();
        let Standing::Done { mut work, .. } = start(&daemon, plan) else {
            panic!();
        };
        let head = runner::head_oid(&home);
        // All but the first, as if none were kept as done.
        work.steps[1..].iter_mut().for_each(|s| s.1 = false);
        let why = String::new();
        let standing = Standing::Failed { work, why };
        daemon.lock().unwrap().home_stands("shop", standing);
        done(&go_on(&daemon, None));
        assert_eq!(runner::head_oid(&home), head);
        let log = std::fs::read_to_string(tmp.0.join("gh.log")).unwrap();
        assert_eq!(log.matches("repo create").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_already_there_is_kept_or_shown() {
        let tmp = TempDir::new();
        let work = tmp.0.join("work");
        let api = work.join("api");
        repo(&tmp, &api);
        std::fs::write(work.join("AGENTS.md"), "ours\n").unwrap();
        std::fs::write(work.join("CLAUDE.md"), "claude\n").unwrap();
        std::fs::write(work.join(".gitignore"), "/docs/").unwrap();
        let (daemon, _said) = daemon(&tmp, &[&api]);
        let Review {
            plan, gitignore, ..
        } = look(&daemon, None, None);
        assert_eq!(plan.agents_md, "ours\n");
        assert!(gitignore.starts_with("/docs/\n/api/\n"));
        // Not as reviewed any more: nothing is written over it unsaid.
        std::fs::write(work.join("AGENTS.md"), "newer\n").unwrap();
        let (_, why) = failed(start(&daemon, plan));
        assert!(why.contains("changed since the review"), "{why}");
        let read = |name: &str| std::fs::read_to_string(work.join(name)).unwrap();
        assert_eq!(read("AGENTS.md"), "newer\n");
        done(&go_on(&daemon, None));
        assert_eq!(read("AGENTS.md"), "ours\n");
        assert_eq!(read("CLAUDE.md"), "claude\n");
        assert_eq!(read(".gitignore"), gitignore);
    }

    #[cfg(unix)]
    #[test]
    fn a_repository_is_added_with_nothing_committed() {
        let tmp = TempDir::new();
        let (api, home) = (tmp.0.join("old/api"), tmp.0.join("home"));
        let url = repo(&tmp, &api);
        repo(&tmp, &home);
        let (daemon, _said) = daemon(&tmp, &[]);
        let head = runner::head_oid(&home);
        let add = |folder: &str, from| Ask::Add {
            home: home.clone(),
            repo: RepoPlan {
                folder: folder.into(),
                from,
            },
        };
        let clone = || RepoFrom::Clone { url: url.clone() };
        done(&ask(&daemon, add("api", clone())).unwrap());
        done(&ask(&daemon, add("new", RepoFrom::New { github: None })).unwrap());
        assert!(home.join("api/.git").is_dir() && home.join("new/.git").is_dir());
        let email = runner::read(&home.join("new"), &["config", "--local", "user.email"]);
        assert_eq!(email.unwrap(), "ann@example.test\n");
        assert_eq!(runner::head_oid(&home), head);
        // One of the user's there is never taken for it.
        std::fs::create_dir_all(home.join("docs")).unwrap();
        let (_, why) = failed(ask(&daemon, add("docs", clone())).unwrap());
        assert!(why.contains("there already"), "{why}");
        assert!(ask(&daemon, add("../x", clone())).is_err());

        // No offer goes over what stands; with none, and nothing to copy,
        // nothing is left standing.
        let offer = || Ask::CopyOffer { home: home.clone() };
        let stands = ask(&daemon, Ask::Standing).unwrap();
        assert!(matches!(stands, Standing::Failed { .. }));
        assert_eq!(ask(&daemon, offer()).unwrap(), stands);
        ask(&daemon, Ask::Dismiss).unwrap();
        assert_eq!(ask(&daemon, offer()).unwrap(), Standing::Idle);
        done(&ask(&daemon, add("more", RepoFrom::New { github: None })).unwrap());
        let file = CopyFile {
            from: "/etc/passwd".into(),
            to: home.join("x"),
            ticked: true,
        };
        assert!(ask(&daemon, Ask::Copy { files: vec![file] }).is_err());
        done(&ask(&daemon, Ask::Copy { files: Vec::new() }).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_drafts_in_a_home_that_is_set_up() {
        let tmp = TempDir::new();
        let home = tmp.0.join("home");
        let (daemon, _said) = daemon(&tmp, &[]);
        let mut held = daemon.lock().unwrap();
        let mut shop = crate::projects::fixtures::project(&[]);
        (shop.id, shop.session) = ("shop".into(), "gerdr-shop".into());
        let herdr = crate::flow::engine::Fake::default();
        let opened = herdr.opened.clone();
        let engine = held.engine();
        engine.herdr = Box::new(herdr);
        engine.projects.projects.push(shop);
        engine.view.cli_agents = [("Codex", "codex"), ("OpenCode", "opencode")]
            .map(|(name, command)| crate::agents::cli::CliAgent {
                name: name.into(),
                command: command.into(),
                icon: crate::agents::icons::AgentIcon::from_agent(command),
            })
            .into();
        let draft = |held: &mut Daemon, agent: &str| {
            held.draft_home("shop", agent)
        };
        let refused = |reply| matches!(reply, Reply::Refused { .. });
        assert!(refused(draft(&mut held, "codex")), "nothing is set up");
        let work = Work {
            plan: plan_of(home.clone()),
            add: false,
            steps: Vec::new(),
        };
        let offer = Vec::new();
        held.home_stands("shop", Standing::Done { work, offer });
        assert!(refused(draft(&mut held, "rm -rf x")), "no agent");
        assert!(refused(draft(&mut held, "opencode")), "it can't be told");
        assert!(opened.lock().unwrap().is_empty());
        let Reply::Done { value, .. } = draft(&mut held, "codex") else {
            panic!("it starts");
        };
        assert_eq!(value, "p1");
        let opened = opened.lock().unwrap();
        let (session, dir, line) = &opened[0];
        assert_eq!((session.as_str(), dir), ("gerdr-shop", &home));
        assert!(line.starts_with("codex ") && line.contains("Do not commit"));
    }

    #[cfg(unix)]
    #[test]
    fn a_project_not_in_the_list_yet_is_looked_at_too() {
        let tmp = TempDir::new();
        let (daemon, _said) = daemon(&tmp, &[]);
        std::fs::remove_file(tmp.0.join("data/projects/shop.json")).unwrap();
        let home = tmp.0.join("home");
        let clone = RepoPlan {
            folder: "api".into(),
            from: RepoFrom::Clone {
                url: "o/api".into(),
            },
        };
        let plan = look(&daemon, Some(&home), Some(vec![clone])).plan;
        let file = shared::parse(&plan.project_toml).unwrap();
        assert_eq!(file.repos[0].url, "https://github.com/o/api.git");
        let dirs: Vec<&Path> = file.workspaces.iter().map(|ws| ws.dir.as_path()).collect();
        assert_eq!(dirs, [Path::new("."), Path::new("api")]);
        // With none yet, the file says so.
        let plan = look(&daemon, Some(&home), None).plan;
        assert!(plan.repos.is_empty());
        let doc: toml_edit::DocumentMut = plan.project_toml.parse().unwrap();
        assert_eq!(doc["home"].as_bool(), Some(true));
        // Looking makes nothing.
        assert!(!home.exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_ask_out_of_turn_is_refused() {
        let tmp = TempDir::new();
        let api = tmp.0.join("work/api");
        repo(&tmp, &api);
        let (daemon, _said) = daemon(&tmp, &[&api]);
        let plan = look(&daemon, None, None).plan;
        let start = |plan: &Plan| Ask::Start {
            plan: Box::new(plan.clone()),
        };
        let mut other = plan.clone();
        other.folder = tmp.0.join("other");
        assert!(ask(&daemon, start(&other)).is_err());
        assert!(ask(&daemon, Ask::Continue { url: None }).is_err());
        {
            let mut daemon = daemon.lock().unwrap();
            daemon.homes().at_work.insert("shop".into());
            for ask in [start(&plan), Ask::Dismiss] {
                let reply = daemon.home_setup("shop", ask);
                assert!(matches!(reply, Reply::Refused { .. }));
            }
            let reply = daemon.home_setup("../shop", Ask::Standing);
            assert!(matches!(reply, Reply::Refused { .. }));
            daemon.homes().at_work.clear();
        }
        ask(&daemon, Ask::Dismiss).unwrap();
        assert!(ask(&daemon, start(&plan)).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_home_with_no_repository_yet_is_set_up() {
        let tmp = TempDir::new();
        let (daemon, _said) = daemon(&tmp, &[]);
        let home = tmp.0.join("home");
        let mut plan = look(&daemon, Some(&home), None).plan;
        plan.author = Author {
            name: "T".into(),
            email: "t@t".into(),
        };
        done(&start(&daemon, plan));
        let file = shared::read(&home).unwrap().unwrap();
        assert!(file.home);
        // A workspace with no tab would close as it opens.
        assert!(file.workspaces.iter().all(|ws| !ws.tabs.is_empty()));
    }

    #[cfg(unix)]
    #[test]
    fn a_kept_setup_follows_the_projects_id_and_one_cut_off_is_not_at_work() {
        let tmp = TempDir::new();
        let (daemon, _said) = daemon(&tmp, &[]);
        let mut daemon = daemon.lock().unwrap();
        let root = daemon.data_root();
        let stands = Standing::LookFailed { why: "no".into() };
        daemon.home_stands("shop", stands.clone());
        // The id changes, and back with another standing.
        std::fs::rename(path(&root, "shop"), path(&root, "web")).unwrap();
        assert_eq!(daemon.home_standing("shop"), Standing::Idle);
        assert_eq!(daemon.home_standing("web"), stands);
        std::fs::rename(path(&root, "web"), path(&root, "shop")).unwrap();
        assert_eq!(daemon.home_standing("shop"), stands);
        assert_eq!(daemon.home_standing("web"), Standing::Idle);

        // A daemon that ended while at work left this.
        let work = Work {
            plan: plan_of(tmp.0.join("home")),
            add: true,
            steps: Vec::new(),
        };
        let at = path(&root, "shop");
        for standing in [Standing::Working(work), Standing::Looking] {
            keep(&at, &standing).unwrap();
            assert!(says_at_work(&at));
            daemon.home_standing("shop");
            assert!(!says_at_work(&at), "{standing:?}");
        }
    }
}
