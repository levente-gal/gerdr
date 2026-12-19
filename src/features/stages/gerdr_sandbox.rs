//! A feature's sandbox from gerdr's side: the Manual test page's buttons, what
//! runs in its tab, and what goes when it goes. `feature::sandbox_run` does
//! the work, off the UI thread.
//!
//! A terminal of a sandbox is a plain one whose shell entered the namespace,
//! so a command typed there or started again stays inside it. It isn't run
//! again after a server restart, when its shell would be outside
//! (`PaneRecord::restart_command`). A web page of the feature's workspace on
//! `localhost` opens inside too (`Gerdr::sandbox_for`), and so reaches this
//! feature's app at the address the app expects.
//!
//! A sandbox runs on the machine writing its feature, or on the one its page
//! picked (`SandboxRun::machine`); a gerdr elsewhere opens its app, looks at its
//! terminals and stops it from there (see `machine_sandbox`).
//!
//! Start asks first which of the project's commands run, in the restart
//! dialog (see `restart`). What is checked stays with the feature
//! (`Feature::sandbox_picks`), not in the project file, and Restart and Reset
//! run the same without asking. A command the feature hasn't been asked about
//! runs, unless the project's line for it is a comment.

#[cfg(feature = "desktop")]
mod desktop;

use crate::features::stages::sandbox_change::SandboxChange;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use serde::{Deserialize, Serialize};

use crate::{
    feature::{
        self, Feature, PerProject, Stage,
        sandbox::Engine,
        sandbox_run::{self, Host, SandboxRun},
        store,
    },
    features::{
        Busy, Done, Job,
        stages::sandbox_model::{StartRefusal, sandbox_start_refusal},
    },
    machines::work::Placed,
    projects::settings_panel::Place,
};

/// What a tab of a sandbox's terminals is called.
pub(crate) const TAB_LABEL: &str = "Sandbox";

/// What a tab of a shell inside a sandbox is called, before its number.
pub(crate) const SHELL_LABEL: &str = "Sandbox shell";

/// What a desktop has the flow daemon do to a feature's sandbox
/// (`flow::Act::SandboxRun`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxAct {
    Start,
    Stop {
        what: StopFor,
    },
    Shell,
    /// Have an agent of the feature's own fix the Prepare step that failed.
    Fix,
}

/// What came of a stage agent's ask of its sandbox (`agent_sandbox`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asked {
    /// It runs already: nothing was done.
    Running,
    /// It starts, or restarts: the record's run started at `since` or
    /// later says how that went.
    Started { since: u64 },
}

/// What stopping a sandbox is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopFor {
    /// It stops, its data kept.
    Stop,
    /// All of it goes.
    Remove,
    /// It starts again on the same data.
    Restart,
    /// It starts again on a new copy of main's data.
    Reset,
}

impl StopFor {
    pub(crate) fn removes(self) -> bool {
        matches!(self, Self::Remove | Self::Reset)
    }

    pub(crate) fn starts_again(self) -> bool {
        matches!(self, Self::Restart | Self::Reset)
    }
}

/// What stopping feature `title`'s sandbox for `what` asks first: its
/// question, body and button. Restart asks nothing.
pub(crate) fn stop_words(what: StopFor, title: &str) -> (String, String, &'static str) {
    let (question, body, go) = match what {
        StopFor::Reset => (
            format!("Reset the data of \u{201c}{title}\u{201d}'s sandbox?"),
            "What was done on its copy of the data is lost.\nMain's data is copied again.",
            "Reset data",
        ),
        StopFor::Remove => (
            format!("Remove the sandbox of \u{201c}{title}\u{201d}?"),
            "Its containers and its copy of the data are lost.",
            "Remove",
        ),
        StopFor::Stop | StopFor::Restart => (
            format!("Stop the sandbox of \u{201c}{title}\u{201d}?"),
            "Its terminals close and its containers stop.\nIts data stays for the next start.",
            "Stop",
        ),
    };
    (question, body.to_owned(), go)
}

/// What a sandbox of feature `title` that can't start for `why` says.
pub(crate) fn start_refusal_text(why: StartRefusal, title: &str) -> String {
    match why {
        StartRefusal::Busy => {
            format!("The sandbox of \u{201c}{title}\u{201d} is being started or stopped")
        }
        StartRefusal::Running => {
            format!("The sandbox of \u{201c}{title}\u{201d} is already running")
        }
        StartRefusal::NoCommands => {
            "Say what the sandbox runs: it starts once you close the settings".into()
        }
    }
}

/// Feature `slug` of `project`'s sandbox folder.
pub fn sandbox_dir(project: &str, slug: &str) -> PathBuf {
    store::dir(None, project, slug).join("sandbox")
}

/// The folder of repository `name` of the project at `root`, outside any
/// feature: that of a single repository is the root itself.
fn main_folder(root: &Path, name: &str) -> Option<PathBuf> {
    let inside = root.join(name);
    if inside.is_dir() {
        return Some(inside);
    }
    (root.file_name()?.to_string_lossy() == name).then(|| root.to_owned())
}

/// A command a sandbox can run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxLine {
    /// Its repository's `feature::repo_key`.
    pub repo: String,
    /// Its repository's folder name.
    pub name: String,
    /// The feature holds that repository: it runs from its worktree.
    pub held: bool,
    /// The branch checked out in that repository's main worktree, when it
    /// runs from there and that is known.
    pub branch: Option<String>,
    /// Where it runs.
    pub dir: PathBuf,
    /// The project's words for it, without a comment's `#`.
    pub words: String,
    /// What runs in `dir`.
    pub command: String,
    /// Whether it runs: as picked, else unless its line is a comment.
    pub on: bool,
    /// It runs before the others, not in a tab: `workflow.prepare`.
    pub first: bool,
}

impl SandboxLine {
    /// Where it runs and when, as the dialog asking about it says.
    pub fn place(&self) -> String {
        let mut place = self.name.clone();
        if !self.held {
            place.push_str(" \u{b7} main worktree");
            if let Some(branch) = &self.branch {
                place.push_str(&format!(", on {branch}"));
            }
        }
        if self.first {
            place.push_str(" \u{b7} runs first");
        }
        place
    }
}

/// The commands `lists` give, each with the folder it runs in: the feature's
/// worktree for a repository it holds, else the repository's main folder, so a
/// project's other services run too, unchanged. What names a main folder then
/// names the worktree. Those not to run are there too, `on` saying so.
pub fn lines_of(
    feature: &Feature,
    lists: &PerProject<BTreeMap<String, Vec<String>>>,
    first: bool,
) -> Vec<SandboxLine> {
    let mut out = Vec::new();
    let mut add = |root: &Path, project: Option<&str>, list: &BTreeMap<String, Vec<String>>| {
        for (name, commands) in list {
            // This machine's settings may name a repository by its folder here,
            // which needn't be its name on the machine that made the feature.
            let held = (feature.repos.iter()).find(|r| {
                r.project.as_deref() == project
                    && (r.name == *name || r.main.file_name().is_some_and(|f| f == name.as_str()))
            });
            let dir = held
                .map(|r| r.worktree.clone())
                .or_else(|| main_folder(root, name));
            let Some(dir) = dir else {
                tracing::warn!("no folder for repository {name}: its commands don't run");
                continue;
            };
            let name = held.map_or(name, |r| &r.name);
            let repo = feature::repo_key(project, name);
            let picks = feature.sandbox_picks.get(&repo);
            for command in commands {
                let command = command.trim();
                let words = command.trim_start_matches('#').trim();
                // Listed under both names, a command runs once.
                let twice = out
                    .iter()
                    .any(|l: &SandboxLine| l.dir == dir && l.words == words);
                if words.is_empty() || twice {
                    continue;
                }
                let picked = picks.and_then(|p| p.get(words)).copied();
                out.push(SandboxLine {
                    repo: repo.clone(),
                    name: name.clone(),
                    held: held.is_some(),
                    branch: None,
                    dir: dir.clone(),
                    words: words.to_owned(),
                    command: sandbox_run::in_worktrees(words, &feature.repos),
                    on: picked.unwrap_or(!command.starts_with('#')),
                    first,
                });
            }
        }
    };
    add(&feature.root, None, &lists.home);
    for link in &feature.links {
        if let Some(list) = lists.links.get(&link.project) {
            add(&link.root, Some(&link.project), list);
        }
    }
    out
}

/// The main worktrees those of `lines` that run do so in.
pub(crate) fn main_folders<'a>(lines: impl IntoIterator<Item = &'a SandboxLine>) -> Vec<PathBuf> {
    let dirs: BTreeSet<PathBuf> = (lines.into_iter())
        .filter(|line| line.on && !line.held)
        .map(|line| line.dir.clone())
        .collect();
    dirs.into_iter().collect()
}

/// Whether anything in `lists` can run.
pub(crate) fn has_commands(lists: &PerProject<BTreeMap<String, Vec<String>>>) -> bool {
    std::iter::once(&lists.home)
        .chain(lists.links.values())
        .flat_map(|list| list.values().flatten())
        .any(|command| !command.trim().is_empty())
}

/// Where page `page` of `run`'s app is, with `ports` listening in it: as its
/// record says, once that port listens, else as `set` says (the project's
/// `sandbox_url`, for a sandbox started before pages were kept), else what
/// looks most like an app.
pub(crate) fn sandbox_url(
    run: &SandboxRun,
    page: usize,
    ports: &[u16],
    set: Option<&str>,
) -> Option<String> {
    if let (None, Some(set)) = (run.pages.get(page), set) {
        return Some(set.to_owned());
    }
    let guess =
        |ports: &[u16]| sandbox_run::app_port(ports).map(|port| format!("http://localhost:{port}"));
    match run.pages.get(page) {
        // The other pages' ports are theirs: a dev server's is among the rest.
        Some(page) if page.guess => {
            let theirs: Vec<u16> = (run.pages.iter())
                .filter(|p| !p.guess)
                .filter_map(|p| local_port(&p.url))
                .collect();
            let rest: Vec<u16> = (ports.iter())
                .copied()
                .filter(|p| !theirs.contains(p))
                .collect();
            guess(&rest)
        }
        // A port no one listens on yet would show the browser's error page.
        Some(page) => match local_port(&page.url) {
            Some(port) if !ports.contains(&port) => None,
            _ => Some(page.url.clone()),
        },
        None => guess(ports),
    }
}

/// What the user hears when page `page` of `run`'s app has nothing listening.
pub(crate) fn nothing_listens(run: &SandboxRun, page: usize) -> String {
    match run.pages.get(page) {
        Some(page) if page.guess => {
            format!("Nothing listens in the sandbox yet, for {}", page.name)
        }
        Some(page) => match local_port(&page.url) {
            Some(port) => format!(
                "Nothing listens on port {port} in the sandbox yet, for {}",
                page.name
            ),
            None => format!("Nothing listens in the sandbox yet, for {}", page.name),
        },
        None => "Nothing listens in the sandbox yet".to_owned(),
    }
}

/// Whether herdr pane `pane` runs a command of `feature`'s sandbox, not
/// stopped.
pub(crate) fn sandbox_pane(feature: &Feature, pane: &str) -> bool {
    (feature.sandbox.as_ref()).is_some_and(|s| !s.stopped && s.panes.iter().any(|p| p == pane))
}

/// Whether `command` opens a page on this machine's `localhost`, which means
/// the sandbox's own inside it. `*.localhost` isn't: apps whose servers run
/// outside the sandbox name their pages that way.
pub(crate) fn is_local_page(command: &str) -> bool {
    host_and_port(command)
        .is_some_and(|(host, _)| matches!(host, "localhost" | "127.0.0.1" | "::1"))
}

/// The port a page on `localhost` is at.
pub(crate) fn local_port(command: &str) -> Option<u16> {
    let (host, port) = host_and_port(command)?;
    matches!(host, "localhost" | "127.0.0.1" | "::1").then_some(port)?
}

/// The host of a page `command` opens, and its port: `None` when what it says of
/// that is no port.
fn host_and_port(command: &str) -> Option<(&str, Option<u16>)> {
    let command = command.trim();
    let (rest, usual) = match command.strip_prefix("http://") {
        Some(rest) => (rest, 80),
        None => (command.strip_prefix("https://")?, 443),
    };
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let (host, port) = match host_port.strip_prefix('[') {
        Some(v6) => {
            let (host, after) = v6.split_once(']').unwrap_or((v6, ""));
            (host, after.strip_prefix(':'))
        }
        None => match host_port.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        },
    };
    Some((host, port.map_or(Some(usual), |p| p.parse().ok())))
}

impl crate::machines::Machines {
    /// Who started a stack another gerdr left, and when it was last there.
    pub(crate) fn left_from_text(&self, from: &LeftFrom, now: u64) -> String {
        let name = if from.id.is_empty() {
            "an older gerdr".to_owned()
        } else if let Some(name) = self.names.get(&from.id) {
            name.clone()
        } else if !from.name.is_empty() {
            from.name.clone()
        } else {
            "another gerdr".to_owned()
        };
        match from.seen {
            Some(at) => format!("{name}, last there {}", crate::sys::clock::ago(now, at)),
            None => name,
        }
    }
}

/// The source of sandboxes' problems on the "!" badge.
pub(crate) const PROBLEMS: &str = "sandbox";

/// The source of what the flow daemon's sandboxes say in the problems list,
/// which it sends every desktop.
pub(crate) const RUN_PROBLEMS: &str = "sandbox-run";

/// The source of what a sandbox needs here and isn't: its own, so a look
/// that finds it clears that only.
const TOOLS_PROBLEMS: &str = "sandbox-tools";

/// The source of what stays paused after a copy cut short, apart: a
/// sandbox's own problems clear when it starts.
const PAUSED_PROBLEMS: &str = "sandbox-paused";

/// A compose project a sandbox of a feature that's gone left.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LeftStack {
    /// The machine it is on, if not this one.
    pub(crate) machine: Option<String>,
    /// What `sandbox::LABEL` says of it.
    pub(crate) feature: String,
    pub(crate) stack: String,
    /// The day it started, as Docker or Podman says.
    pub(crate) started: String,
    /// What runs it.
    pub(crate) engine: Engine,
    /// The gerdr that started it, if not this one.
    pub(crate) from: Option<LeftFrom>,
}

/// The gerdr that started a stack another one found.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LeftFrom {
    /// Its machine id: empty for what started before owners were noted.
    pub(crate) id: String,
    /// What it calls itself, from what it left on that machine.
    pub(crate) name: String,
    /// When it was last there, from the same.
    pub(crate) seen: Option<u64>,
}

/// What tells another gerdr still around from one that is gone.
struct Others<'a> {
    /// The machines connected here.
    up: &'a [String],
    /// The gerdrs that reached the machine looked at; none if that couldn't
    /// be read.
    reached: Option<&'a [crate::machines::reach::Reached]>,
    now: u64,
}

/// Whether this gerdr knows feature `slug` still: its own, one it shows of another
/// machine, or one whose removal waits for `machine`.
fn feature_known(project: &str, slug: &str, machine: Option<&str>) -> bool {
    let data = crate::projects::data_dir();
    let has = |root: Option<&std::path::Path>| {
        store::dir(root, project, slug)
            .join("feature.json")
            .exists()
    };
    has(None)
        // Running here for the machine that writes it now.
        || (machine.is_none()
            && (crate::machines::lease::own_sandbox_dir(project, slug))
                .join(crate::feature::lease::KEPT)
                .exists())
        || (crate::feature::view::kept_ids(&data).iter())
            .any(|id| has(Some(&crate::feature::view::root(&data, id))))
        || machine
            .is_some_and(|id| crate::machines::remote_sandbox::left_file(id, project, slug).exists())
}

/// Of what `found` on `machine` (none: here), what this gerdr can offer to remove:
/// the sandboxes of features it doesn't know. What says it is this gerdr's is its
/// own, and so is what started here before owners were noted. A machine can hold
/// the sandboxes of several gerdrs: another's is offered too, saying whose, unless
/// that gerdr is connected here or was on that machine lately, as it answers for
/// its own then.
fn left_behind(
    found: Vec<sandbox_run::Labelled>,
    machine: Option<&str>,
    own: Option<&str>,
    others: &Others,
    known: impl Fn(&str, &str) -> bool,
) -> Vec<LeftStack> {
    (found.into_iter())
        .filter(|left| {
            (left.feature.split_once('/')).is_some_and(|(project, slug)| !known(project, slug))
        })
        .filter_map(|left| {
            let mine = match left.owner.as_str() {
                "" => machine.is_none(),
                owner => own == Some(owner),
            };
            let from = match mine {
                true => None,
                false => {
                    let reached = others.reached?.iter().find(|r| r.id == left.owner);
                    let around = reached.is_some_and(|r| r.around(others.now));
                    if others.up.contains(&left.owner) || around {
                        return None;
                    }
                    Some(LeftFrom {
                        id: left.owner,
                        name: reached.map(|r| r.name.clone()).unwrap_or_default(),
                        seen: reached.map(|r| r.at),
                    })
                }
            };
            Some(LeftStack {
                machine: machine.map(str::to_owned),
                feature: left.feature,
                stack: left.stack,
                started: left.started,
                engine: left.engine,
                from,
            })
        })
        .collect()
}

/// What the problems list says of a sandbox that didn't start.
pub(crate) fn failed_text(title: &str, why: &str) -> String {
    format!("The sandbox of \u{201c}{title}\u{201d} didn't start: {why}")
}

/// What the problems list says of a running sandbox with `found` out of reach.
pub(crate) fn out_of_reach_problem(title: &str, found: &[String]) -> String {
    format!(
        "The sandbox of \u{201c}{title}\u{201d} {}",
        sandbox_run::out_of_reach_text(found)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labelled(feature: &str, owner: &str) -> sandbox_run::Labelled {
        sandbox_run::Labelled {
            feature: feature.into(),
            stack: format!("gerdr-{feature}"),
            owner: owner.into(),
            started: "2026-11-07".into(),
            engine: Engine::Docker,
        }
    }

    const NOW: u64 = 1_000_000_000;

    fn no_others() -> Others<'static> {
        Others {
            up: &[],
            reached: Some(&[]),
            now: NOW,
        }
    }

    /// What is offered of a few stacks on `on`: each feature, and whose it is
    /// if not this gerdr's.
    fn found(on: Option<&str>, known: &[&str], others: &Others) -> Vec<(String, Option<String>)> {
        let all = vec![
            labelled("p/mine", "me"),
            labelled("p/known", "me"),
            labelled("p/other", "them"),
            labelled("p/old", ""),
            labelled("no slash", "me"),
        ];
        left_behind(all, on, Some("me"), others, |project, slug| {
            known.contains(&format!("{project}/{slug}").as_str())
        })
        .into_iter()
        .map(|left| (left.feature, left.from.map(|from| from.id)))
        .collect()
    }

    fn of(feature: &str, from: Option<&str>) -> (String, Option<String>) {
        (feature.to_owned(), from.map(str::to_owned))
    }

    #[test]
    fn a_gone_feature_is_this_gerdrs_only_if_its_sandbox_says_so() {
        assert_eq!(
            found(Some("w"), &["p/known"], &no_others()),
            [
                of("p/mine", None),
                of("p/other", Some("them")),
                of("p/old", Some(""))
            ]
        );
        // Here, what started before owners were noted is this gerdr's.
        assert_eq!(
            found(None, &["p/known"], &no_others()),
            [
                of("p/mine", None),
                of("p/other", Some("them")),
                of("p/old", None)
            ]
        );
        let all = ["p/known", "p/mine", "p/other", "p/old"];
        assert!(found(Some("w"), &all, &no_others()).is_empty());
    }

    #[test]
    fn another_gerdr_still_around_answers_for_its_own() {
        let up = ["them".to_owned()];
        let connected = Others {
            up: &up,
            ..no_others()
        };
        assert_eq!(
            found(Some("w"), &["p/known"], &connected),
            [of("p/mine", None), of("p/old", Some(""))]
        );
        let lately = [crate::machines::reach::Reached {
            id: "them".into(),
            name: "laptop".into(),
            at: NOW - 60,
            ..Default::default()
        }];
        let there = Others {
            reached: Some(&lately),
            ..no_others()
        };
        assert_eq!(found(Some("w"), &["p/known"], &there).len(), 2);
        let long_ago = [crate::machines::reach::Reached {
            at: NOW - crate::machines::reach::AROUND - 1,
            ..lately[0].clone()
        }];
        let gone = Others {
            reached: Some(&long_ago),
            ..no_others()
        };
        let all = vec![labelled("p/other", "them")];
        let left = left_behind(all, Some("w"), Some("me"), &gone, |_, _| false);
        let from = left[0].from.as_ref().unwrap();
        assert_eq!(
            (from.name.as_str(), from.seen),
            ("laptop", Some(long_ago[0].at))
        );
        // Not knowing who was there, another gerdr's isn't offered.
        let unsure = Others {
            reached: None,
            ..no_others()
        };
        assert_eq!(
            found(Some("w"), &["p/known"], &unsure),
            [of("p/mine", None)]
        );
    }

    #[test]
    fn a_stack_left_on_a_machine_says_which() {
        let all = vec![labelled("p/mine", "me")];
        let left = left_behind(all, Some("w"), Some("me"), &no_others(), |_, _| false);
        assert_eq!(left[0].machine.as_deref(), Some("w"));
        assert_eq!(left[0].stack, "gerdr-p/mine");
        assert_eq!(left[0].started, "2026-11-07");
    }

    #[test]
    fn with_no_id_of_its_own_a_gerdr_claims_nothing_on_a_machine() {
        let all = vec![labelled("p/mine", "me"), labelled("p/old", "")];
        let left = left_behind(all, Some("w"), None, &no_others(), |_, _| false);
        assert!(left.iter().all(|left| left.from.is_some()));
    }

    #[test]
    fn local_pages_are_told_from_others() {
        assert!(is_local_page("http://localhost:4200/x?y"));
        assert!(is_local_page("https://localhost"));
        assert!(is_local_page("http://127.0.0.1:9000"));
        assert!(is_local_page("http://[::1]:3000/a"));
        assert!(!is_local_page("http://proj.localhost:3773"));
        assert!(!is_local_page("https://github.com"));
        assert!(!is_local_page("chromium http://localhost:1"));
        assert!(!is_local_page("zed"));
    }

    #[test]
    fn a_guessed_page_opens_what_listens_past_the_other_pages() {
        use crate::feature::sandbox_pages::Page;
        let page = |name: &str, url: &str, guess: bool| Page {
            name: name.into(),
            url: url.into(),
            guess,
        };
        let run = SandboxRun {
            pages: vec![
                page("App", "http://localhost/", true),
                page("Web app", "http://localhost:9000/", false),
                page("Django admin", "http://localhost:9000/admin/", false),
            ],
            ..SandboxRun::default()
        };
        let url = |page, ports: &[u16]| sandbox_url(&run, page, ports, None);
        assert_eq!(
            url(0, &[9000, 6379, 4200]).as_deref(),
            Some("http://localhost:4200")
        );
        assert_eq!(
            url(2, &[9000, 4200]).as_deref(),
            Some("http://localhost:9000/admin/")
        );
        assert_eq!(url(0, &[9000]), None);
        assert_eq!(
            nothing_listens(&run, 0),
            "Nothing listens in the sandbox yet, for App"
        );
    }

    #[test]
    fn a_local_page_says_its_port() {
        assert_eq!(local_port("http://localhost:4200/x?y"), Some(4200));
        assert_eq!(local_port("https://localhost"), Some(443));
        assert_eq!(local_port("http://127.0.0.1"), Some(80));
        assert_eq!(local_port("http://[::1]:3000/a"), Some(3000));
        assert_eq!(local_port("http://localhost:nope"), None);
        assert_eq!(local_port("http://proj.localhost:3773"), None);
        assert_eq!(local_port("https://github.com"), None);
    }

    fn feature_with(root: &Path) -> Feature {
        let mut repo = crate::features::fixtures::repo("api", true);
        repo.main = root.join("api");
        repo.worktree = root.join(".features/x/api");
        let mut f = crate::features::fixtures::feature("x", vec![repo], 0);
        f.root = root.to_owned();
        f
    }

    #[test]
    fn a_repository_held_runs_in_its_worktree_others_in_main() {
        let root = std::env::temp_dir().join(format!("gerdr-sandbox-{}", std::process::id()));
        std::fs::create_dir_all(root.join("web")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        let f = feature_with(&root);
        let api_main = f.repos[0].main.display().to_string();
        let lists = PerProject::all(BTreeMap::from([
            (
                "api".to_owned(),
                vec![
                    format!("{api_main}/.venv/bin/python run.py"),
                    "# celery beat".to_owned(),
                    "  ".to_owned(),
                ],
            ),
            ("web".to_owned(), vec!["npm run dev".to_owned()]),
            ("docs".to_owned(), vec!["# mkdocs serve".to_owned()]),
            ("gone".to_owned(), vec!["nope".to_owned()]),
        ]));
        let lines = lines_of(&f, &lists, false);
        let worktree = f.repos[0].worktree.clone();
        let runs: Vec<_> = (lines.iter().filter(|l| l.on))
            .map(|l| (l.dir.clone(), l.command.clone()))
            .collect();
        assert_eq!(
            runs,
            [
                (
                    worktree.clone(),
                    format!("{}/.venv/bin/python run.py", worktree.display())
                ),
                (root.join("web"), "npm run dev".to_owned()),
            ]
        );
        assert_eq!(main_folders(&lines), [root.join("web")]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_repository_named_by_its_folder_here_runs_in_its_worktree_once() {
        let root = PathBuf::from("/w/AssetTag");
        let mut f = feature_with(&root);
        f.repos[0].main = PathBuf::from("/w/Asset-Track");
        let lists = PerProject::all(BTreeMap::from([
            ("Asset-Track".to_owned(), vec!["runserver".to_owned()]),
            ("api".to_owned(), vec!["runserver".to_owned()]),
        ]));
        let lines = lines_of(&f, &lists, false);
        let runs: Vec<_> = (lines.iter())
            .map(|l| (l.repo.as_str(), l.dir.clone(), l.words.as_str()))
            .collect();
        assert_eq!(runs, [("api", root.join(".features/x/api"), "runserver")]);
    }

    /// `f`'s lines of a repository `api`, written as `written`.
    fn on_of(f: &Feature, written: &[&str]) -> Vec<(String, bool)> {
        let written = written.iter().map(|&line| line.to_owned()).collect();
        let lists = PerProject::all(BTreeMap::from([("api".to_owned(), written)]));
        (lines_of(f, &lists, false).into_iter())
            .map(|l| (l.words, l.on))
            .collect()
    }

    #[test]
    fn a_comment_is_listed_unchecked_and_a_pick_goes_over_what_the_project_says() {
        let root = std::env::temp_dir().join(format!("gerdr-picks-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut f = feature_with(&root);
        let written = ["runserver", "# celery beat", "#", "npm start"];
        assert_eq!(
            on_of(&f, &written),
            [
                ("runserver".to_owned(), true),
                ("celery beat".to_owned(), false),
                ("npm start".to_owned(), true),
            ]
        );
        let picks = BTreeMap::from([
            ("runserver".to_owned(), false),
            ("celery beat".to_owned(), true),
        ]);
        f.sandbox_picks.insert("api".to_owned(), picks);
        assert_eq!(
            on_of(&f, &written),
            [
                ("runserver".to_owned(), false),
                ("celery beat".to_owned(), true),
                // Not asked about yet: as the project says.
                ("npm start".to_owned(), true),
            ]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_line_says_where_and_when_it_runs() {
        let line = SandboxLine {
            repo: "web".to_owned(),
            name: "web".to_owned(),
            held: true,
            branch: None,
            dir: PathBuf::new(),
            words: "npm start".to_owned(),
            command: "npm start".to_owned(),
            on: true,
            first: false,
        };
        assert_eq!(line.place(), "web");
        let outside = SandboxLine {
            held: false,
            first: true,
            ..line
        };
        assert_eq!(
            outside.place(),
            "web \u{b7} main worktree \u{b7} runs first"
        );
        let on_branch = SandboxLine {
            branch: Some("dev".to_owned()),
            first: false,
            ..outside
        };
        assert_eq!(on_branch.place(), "web \u{b7} main worktree, on dev");
    }

    #[test]
    fn only_a_comment_or_blank_still_counts_as_said() {
        let some =
            |line: &str| PerProject::all(BTreeMap::from([("a".to_owned(), vec![line.to_owned()])]));
        assert!(has_commands(&some("npm run dev")));
        // A comment says on purpose that nothing runs: containers alone.
        assert!(has_commands(&some("# nothing")));
        assert!(!has_commands(&some("  ")));
        assert!(!has_commands(&PerProject::all(BTreeMap::new())));
    }

    #[test]
    fn a_single_repository_is_its_root() {
        let root = std::env::temp_dir().join(format!("gerdr-single-{}", std::process::id()));
        let single = root.join("api");
        std::fs::create_dir_all(&single).unwrap();
        assert_eq!(main_folder(&single, "api"), Some(single.clone()));
        assert_eq!(main_folder(&root, "api"), Some(single.clone()));
        assert_eq!(main_folder(&root, "web"), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn machines_name_who_left_a_stack() {
        let mut machines = crate::machines::Machines::default();
        let from = |id: &str, name: &str, seen| LeftFrom {
            id: id.into(),
            name: name.into(),
            seen,
        };
        assert_eq!(
            machines.left_from_text(&from("", "x", None), 0),
            "an older gerdr"
        );
        assert_eq!(
            machines.left_from_text(&from("m1", "", None), 0),
            "another gerdr"
        );
        assert_eq!(
            machines.left_from_text(&from("m1", "Desk", Some(700)), 1000),
            "Desk, last there 5m ago"
        );
        machines.names.insert("m1".into(), "Laptop".into());
        assert_eq!(
            machines.left_from_text(&from("m1", "Desk", None), 0),
            "Laptop"
        );
    }
}
