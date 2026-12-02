//! A project run: an agent's work of no one feature, for the team. The retro
//! across features reads the records the team's features left in git
//! (`feature::record`) since the last one and proposes what would stop
//! what repeats in them. Like a feature's retro, it writes proposals
//! (`feature::proposals`), reviewed in a file's tab (`DocFile::Proposal`):
//! approved, a team files them as issues, with an umbrella issue saying
//! what the run read, which is also where the next run starts from; or they
//! become one feature.
//!
//! The architecture review looks over the whole codebase instead, for the
//! modules a deeper one would make simpler, and ends the same way. It falls
//! due every so many days (`team::Architecture`), counted from its last
//! umbrella issue: then the inbox of its owner, and no one else's, says so
//! (`due`). It changes no code; the review says so when its agent did.
//!
//! Each run keeps its files under `<data>/runs/<id>/`, its id the second it
//! started.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::*;
use crate::git::runner::{self, Reach};
use crate::{
    feature::proposals::{self, Proposal},
    inbox::tracker::{ARCHITECTURE_LABEL, Conn, Filed, RETRO_LABEL},
};

/// The proposals, in a run's folder.
pub(crate) const FILE: &str = "proposals.md";
/// Their review comments.
const COMMENTS: &str = "proposals-comments.json";
/// The comments they were last sent back with, for its agent.
const SENT: &str = "proposals-sent.md";
const RUN: &str = "run.json";
/// How many records the first retro across features reads, and the most
/// any reads.
const FIRST: usize = 5;
const MOST: usize = 10;
/// Why a run's proposals filed or made into a feature can't change.
pub(crate) const MADE: &str = "These proposals are issues or a feature already";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    Retro,
    Architecture,
}

impl RunKind {
    /// What it is, as titles say it.
    pub fn what(self) -> &'static str {
        match self {
            RunKind::Retro => "Retro across features",
            RunKind::Architecture => "Architecture review",
        }
    }

    /// The label of its umbrella issues.
    pub(crate) fn label(self) -> &'static str {
        match self {
            RunKind::Retro => RETRO_LABEL,
            RunKind::Architecture => ARCHITECTURE_LABEL,
        }
    }

    /// The skills its agent works by, where installed: its method first.
    fn skills(self) -> Vec<String> {
        match self {
            RunKind::Retro => RETRO_SKILLS,
            RunKind::Architecture => ARCHITECTURE_SKILLS,
        }
        .iter()
        .map(|n| (*n).to_owned())
        .collect()
    }

    /// The skill whose method its agent works by (`method.md`).
    fn method(self) -> &'static str {
        match self {
            RunKind::Retro => RETRO_SKILLS[0],
            RunKind::Architecture => ARCHITECTURE_SKILLS[0],
        }
    }

    /// The Features menu's row that reviews its last proposals.
    fn review_label(self) -> &'static str {
        match self {
            RunKind::Retro => "Review retro across features",
            RunKind::Architecture => "Review architecture proposals",
        }
    }
}

/// The skills a retro's agent works by: the first its method, read from
/// its file, as the user only may invoke it.
pub(crate) const RETRO_SKILLS: &[&str] = &["retro", "writing-for-agents"];

/// The skills an architecture review's agent works by, as `RETRO_SKILLS`.
const ARCHITECTURE_SKILLS: &[&str] = &["improve-codebase-architecture", "codebase-design"];

/// A project run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Run {
    pub id: u64,
    pub project: String,
    pub kind: RunKind,
    /// The project's home folder it ran in.
    pub home: PathBuf,
    /// The features whose records it read, by slug.
    #[serde(default)]
    pub features: Vec<String>,
    /// The agents it started, so far.
    #[serde(default)]
    pub agents: u32,
    /// The herdr pane of its last agent, for comments sent back to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    /// The issues its proposals were filed as, the first ones, so far; then
    /// its umbrella's key, once all were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filed: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub umbrella: Option<String>,
    /// The features its proposals were made into, once none is left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<String>,
    /// The features made so far, by proposal (counted from 0): those
    /// aren't filed, nor offered again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub features_made: BTreeMap<usize, String>,
    /// The home's changed files as it started (`git status --porcelain`),
    /// not counted as its agent's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
    /// The files changed since, as its review last found them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
}

impl Run {
    /// Its proposals were filed, with their umbrella, or made into a
    /// feature.
    pub fn done(&self) -> bool {
        self.umbrella.is_some() || self.made.is_some()
    }

    /// No more of its proposals can be made features: done, or some
    /// filed already.
    pub fn locked(&self) -> bool {
        self.done() || !self.filed.is_empty()
    }

    /// Its proposals can't be written again: locked, or some made
    /// features already.
    pub fn kept(&self) -> bool {
        self.locked() || !self.features_made.is_empty()
    }

    /// Of `found` its proposals, those not made features, with their
    /// place among them all.
    pub fn open(&self, found: Vec<Proposal>) -> Vec<(usize, Proposal)> {
        (found.into_iter().enumerate())
            .filter(|(n, _)| !self.features_made.contains_key(n))
            .collect()
    }

    /// What it is, as titles say it.
    pub fn what(&self) -> &'static str {
        self.kind.what()
    }
}

/// Run `id`'s folder.
pub(crate) fn dir(id: u64) -> PathBuf {
    crate::projects::data_dir()
        .join("runs")
        .join(id.to_string())
}

/// Run `id`'s proposals.
pub(crate) fn path(id: u64) -> PathBuf {
    dir(id).join(FILE)
}

/// Their review comments.
/// Where run `id` keeps the team's open issues ready to start, as it
/// began, for its agent not to propose them again.
pub(crate) fn open_path(id: u64) -> PathBuf {
    dir(id).join("open-issues.md")
}

/// `issues`, a line each: key and title.
fn open_list(issues: &[crate::inbox::issues::Issue]) -> String {
    (issues.iter())
        .map(|i| format!("- {} {}\n", i.key, i.title))
        .collect()
}

pub(crate) fn comments_path(id: u64) -> PathBuf {
    dir(id).join(COMMENTS)
}

/// Run `id`, as last kept.
pub(crate) fn load(id: u64) -> Option<Run> {
    let text = std::fs::read_to_string(dir(id).join(RUN)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save(run: &Run) -> Result<(), String> {
    let path = dir(run.id).join(RUN);
    let json = serde_json::to_vec_pretty(run).map_err(|e| e.to_string())?;
    (path.parent().map_or(Ok(()), std::fs::create_dir_all))
        .and_then(|()| crate::projects::write_atomic(&path, &json))
        .map_err(|err| format!("Couldn't keep run {}: {err}", run.id))
}

/// `project`'s newest run of `kind`, if any.
pub(crate) fn latest(project: &str, kind: RunKind) -> Option<Run> {
    let all = std::fs::read_dir(crate::projects::data_dir().join("runs")).ok()?;
    (all.flatten())
        .filter_map(|e| e.file_name().to_str()?.parse::<u64>().ok())
        .filter_map(load)
        .filter(|r| r.project == project && r.kind == kind)
        .max_by_key(|r| r.id)
}

/// Where run `id` stands, as its review's header says it.
pub(crate) fn state(id: u64) -> String {
    let run = load(id);
    let changed = (run.as_ref()).map_or(&[][..], |r| r.changed.as_slice());
    let stands = stands(run.clone());
    match changed {
        [] => stands,
        files => format!(
            "its agent changed {}: look before you approve \u{b7} {stands}",
            files.join(", ")
        ),
    }
}

fn stands(run: Option<Run>) -> String {
    match run {
        Some(Run {
            umbrella: Some(u),
            filed,
            ..
        }) => format!("filed as issues {} under {u}", filed.join(", ")),
        Some(run) if !run.filed.is_empty() => format!(
            "filed as issues {} so far: Approve files the rest",
            run.filed.join(", ")
        ),
        Some(Run {
            made: Some(slug), ..
        }) => format!("made into feature {slug}"),
        Some(run) if !run.features_made.is_empty() => format!(
            "made into feature {} so far: Approve files the rest or makes another one a feature",
            made_list(&run)
        ),
        _ => "Approve files its proposals as issues for the team, or makes a feature".into(),
    }
}

/// The features made from `run`'s proposals so far, in proposal order.
fn made_list(run: &Run) -> String {
    (run.features_made.values().cloned())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Why run `id`'s proposals can't be edited now. None: they can.
pub(crate) fn locked(id: u64) -> Option<&'static str> {
    load(id).filter(Run::kept).map(|_| MADE)
}

/// The home's changed files, as `git status --porcelain` lists them.
fn status(home: &Path) -> Result<Vec<String>, String> {
    let out = runner::run(
        home,
        &["status", "--porcelain", "--untracked-files=all"],
        Reach::Read,
    )?;
    Ok(out
        .lines()
        .map(|l| l.get(3..).unwrap_or(l).to_owned())
        .collect())
}

/// When the architecture review of a team falls due for me, `me` my names
/// on its tracker: `None` when it isn't mine, or isn't due by `now`; else
/// since when, its last umbrella filed at `last` (none: always due, since
/// 0).
pub(crate) fn due(
    arch: &crate::projects::team::Architecture,
    me: &[String],
    last: Option<u64>,
    now: u64,
) -> Option<u64> {
    let mine = me.iter().any(|m| m.eq_ignore_ascii_case(&arch.owner));
    let since = last.map_or(0, |at| at + u64::from(arch.every) * 86_400);
    (mine && now >= since).then_some(since)
}

/// Whether the architecture review of the team of project home `home` is
/// due for me, and since when, with its days between: `None` with no
/// team, no review, or when it isn't. Blocks.
pub(crate) fn due_here(
    home: &Path,
    linear: Option<&crate::config::Linear>,
) -> Result<Option<(u64, u32)>, String> {
    let Some(team) = crate::projects::team::read(home)? else {
        return Ok(None);
    };
    let Some(arch) = team.architecture.as_ref() else {
        return Ok(None);
    };
    let conn = Conn {
        tracker: &team.tracker,
        root: home,
        linear,
    };
    let me = conn.me()?;
    if !me.iter().any(|m| m.eq_ignore_ascii_case(&arch.owner)) {
        return Ok(None);
    }
    let last = conn.last(ARCHITECTURE_LABEL)?;
    let last = last.and_then(|l| crate::ai_work::locate::iso_secs(&l.created));
    Ok(due(arch, &me, last, crate::feature::now()).map(|since| (since, arch.every)))
}

/// The slugs of the records to read, out of those `shipped` (when, slug):
/// those shipped after `cutoff`, the last run, newest first, `MOST` at the
/// most; with no run before, the `FIRST` newest.
pub(crate) fn pick(mut shipped: Vec<(u64, String)>, cutoff: Option<u64>) -> Vec<String> {
    shipped.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let most = if cutoff.is_some() { MOST } else { FIRST };
    (shipped.into_iter())
        .filter(|(at, _)| cutoff.is_none_or(|c| *at > c))
        .take(most)
        .map(|(_, slug)| slug)
        .collect()
}

/// A record read from git: its slug, its JSON, its brief and when it
/// shipped.
struct Read {
    slug: String,
    record: String,
    brief: Option<String>,
    shipped: u64,
}

/// The team's records in home repository `home`, as origin has them
/// (fetched first; as last fetched, or the checkout's, when that fails).
fn team_records(home: &Path) -> Result<Vec<Read>, String> {
    if let Err(why) = runner::run(home, &["fetch", "-q", "origin"], Reach::Network) {
        tracing::warn!("fetching origin into {}: {why}", home.display());
    }
    let rev = runner::run(
        home,
        &["rev-parse", "--abbrev-ref", "@{upstream}"],
        Reach::Read,
    )
    .map(|r| r.trim().to_owned())
    .unwrap_or_else(|_| "HEAD".into());
    let listed = runner::run(
        home,
        &[
            "ls-tree",
            "-r",
            "--name-only",
            &rev,
            "--",
            crate::feature::record::DIR,
        ],
        Reach::Read,
    )?;
    let mut out = Vec::new();
    for file in listed.lines().filter(|l| l.ends_with("/record.json")) {
        let Some(folder) = file.strip_suffix("/record.json") else {
            continue;
        };
        let slug = folder.rsplit('/').next().unwrap_or_default().to_owned();
        let record = runner::run(home, &["show", &format!("{rev}:{file}")], Reach::Read)?;
        let shipped = (serde_json::from_str::<serde_json::Value>(&record).ok())
            .and_then(|v| v["shipped"].as_u64())
            .unwrap_or(0);
        let brief = runner::run(
            home,
            &["show", &format!("{rev}:{folder}/brief.md")],
            Reach::Read,
        )
        .ok();
        out.push(Read {
            slug,
            record,
            brief,
            shipped,
        });
    }
    Ok(out)
}

/// A new run of `kind` for project `project`, in its home `home`: for a
/// retro across features, the records since the last one read and kept in
/// its folder. Blocks.
fn prepare(
    kind: RunKind,
    project: String,
    home: PathBuf,
    linear: Option<crate::config::Linear>,
) -> Result<Run, String> {
    let team = crate::projects::team::read(&home)?.ok_or_else(|| {
        format!(
            "{} needs the team's settings (.gerdr/team.toml)",
            kind.what()
        )
    })?;
    let conn = Conn {
        tracker: &team.tracker,
        root: &home,
        linear: linear.as_ref(),
    };
    // Best effort: a tracker that can't be read now leaves the list out,
    // and filing says what is wrong with it later.
    let open = conn.ready(&team.ready_label).unwrap_or_else(|err| {
        tracing::warn!("no open issues for {}: {err}", kind.what());
        Vec::new()
    });
    let id = crate::feature::now();
    let before = status(&home)?;
    let run = Run {
        id,
        project,
        kind,
        home,
        features: Vec::new(),
        agents: 0,
        pane: None,
        filed: Vec::new(),
        umbrella: None,
        made: None,
        features_made: BTreeMap::new(),
        before,
        changed: Vec::new(),
    };
    let run = match kind {
        RunKind::Retro => read_records(run, linear)?,
        RunKind::Architecture => run,
    };
    save(&run)?;
    if !open.is_empty() {
        let at = open_path(run.id);
        std::fs::write(&at, open_list(&open))
            .map_err(|e| format!("Couldn't write {}: {e}", at.display()))?;
    }
    Ok(run)
}

/// `run`, a retro across features, with the team's records since the last
/// one read and kept in its folder.
fn read_records(mut run: Run, linear: Option<crate::config::Linear>) -> Result<Run, String> {
    let home = run.home.clone();
    let team = crate::projects::team::read(&home)?
        .ok_or("A retro across features needs the team's settings (.gerdr/team.toml)")?;
    let conn = Conn {
        tracker: &team.tracker,
        root: &home,
        linear: linear.as_ref(),
    };
    let last = conn.last(RETRO_LABEL)?;
    let cutoff = last
        .as_ref()
        .and_then(|l| crate::ai_work::locate::iso_secs(&l.created));
    let records = team_records(&home)?;
    let picked = pick(
        records
            .iter()
            .map(|r| (r.shipped, r.slug.clone()))
            .collect(),
        cutoff,
    );
    // A pattern needs two features to repeat in: with one, the agent can
    // only say so.
    if let [one] = picked.as_slice() {
        return Err(format!(
            "A retro across features looks for what repeats, so it needs two features shipped \
             since the last one; only {one} has"
        ));
    }
    if picked.is_empty() {
        return Err(match last {
            Some(l) => format!(
                "No feature has shipped a record since the last retro across features ({})",
                l.key
            ),
            None => "No feature has shipped a record yet: they come with the team's ships".into(),
        });
    }
    let folder = dir(run.id);
    for read in records.iter().filter(|r| picked.contains(&r.slug)) {
        let at = folder.join("features").join(&read.slug);
        std::fs::create_dir_all(&at).map_err(|e| format!("Couldn't make {}: {e}", at.display()))?;
        let wrote =
            std::fs::write(at.join("record.json"), &read.record).and_then(|()| match &read.brief {
                Some(brief) => std::fs::write(at.join("brief.md"), brief),
                None => Ok(()),
            });
        wrote.map_err(|e| format!("Couldn't keep the record of {}: {e}", read.slug))?;
    }
    run.features = picked;
    Ok(run)
}

/// `project`'s last run of `kind`, when it waits with proposals not filed
/// nor made a feature.
fn waiting(project: &str, kind: RunKind) -> Option<Run> {
    latest(project, kind).filter(|run| !run.done() && path(run.id).is_file())
}

/// The umbrella issue of `run`, `filed` its proposals' issues (key,
/// title): its title and body.
fn umbrella(run: &Run, filed: &[(String, String)]) -> (String, String) {
    let days = (run.id / 86_400) as i64;
    let (y, m, d) = crate::ai_work::locate::civil(days);
    let title = format!("{} {y}-{m:02}-{d:02}", run.what());
    let mut body = match run.kind {
        RunKind::Retro => String::from(
            "What gerdr's retro across features read, and the issues it filed.\n\nFeatures:\n",
        ),
        RunKind::Architecture => String::from(
            "The issues gerdr's architecture review filed. The next review falls due counted \
             from this one.\n",
        ),
    };
    for slug in &run.features {
        body.push_str(&format!("- {slug}\n"));
    }
    body.push_str("\nIssues:\n");
    for (key, title) in filed {
        body.push_str(&format!("- {key} {title}\n"));
    }
    if filed.is_empty() && run.features_made.is_empty() {
        body.push_str("- none: it proposed nothing\n");
    }
    if !run.features_made.is_empty() {
        body.push_str("\nMade features by whoever ran it:\n");
        for slug in run.features_made.values() {
            body.push_str(&format!("- {slug}\n"));
        }
    }
    (title, body)
}

impl Gerdr {
    /// The Features menu's rows of the project runs: there only for a
    /// project of a team; a kind's Review once its last one has proposals
    /// not filed nor made a feature.
    pub(crate) fn project_run_items(&self) -> Vec<crate::ui::menu::MenuItem> {
        use crate::ui::menu::{MenuAction, MenuItem};
        let (Some(project), Some(home)) = (self.project.as_deref(), self.project_home()) else {
            return Vec::new();
        };
        if !home.join(crate::projects::team::FILE).is_file() {
            return Vec::new();
        }
        let mut items = Vec::new();
        for kind in [RunKind::Retro, RunKind::Architecture] {
            items.push(MenuItem::new(kind.what(), MenuAction::StartRun(kind)));
            if waiting(project, kind).is_some() {
                items.push(MenuItem::new(
                    kind.review_label(),
                    MenuAction::ReviewRun(kind),
                ));
            }
        }
        items
    }

    /// Start a run of `kind` for the shown project: off the thread, its
    /// folder made (for a retro across features, the team's records since
    /// the last one read), then its agent.
    pub(crate) fn start_run(&mut self, kind: RunKind) {
        let what = kind.what().to_lowercase();
        if !self.ask_skills(
            &kind.skills(),
            &what,
            crate::ui::confirm::Then::StartRun(kind),
        ) {
            self.start_run_without_skills(kind);
        }
    }

    /// Start a run of `kind` as `start_run` does, not asking for its skills.
    pub(crate) fn start_run_without_skills(&mut self, kind: RunKind) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let Some(home) = self.project_home() else {
            return self.show_warning(format!(
                "Add a workspace with a folder to run the {} in",
                kind.what().to_lowercase()
            ));
        };
        let linear = self.inbox.linear.clone();
        let doing = match kind {
            RunKind::Retro => "Reading the team's records\u{2026}".to_owned(),
            RunKind::Architecture => "Starting the architecture review\u{2026}".to_owned(),
        };
        self.toast(doing, crate::ui::toast::Level::Info);
        self.feature_work(None, move |_| Done::RunReady {
            result: prepare(kind, project, home, linear),
        });
    }

    /// The inbox's due run of `kind`: its proposals reviewed when its
    /// last one waits with them, else a new one started.
    pub(crate) fn due_run(&mut self, kind: RunKind) {
        match self.project.as_deref().and_then(|p| waiting(p, kind)) {
            Some(_) => self.review_run(kind),
            None => self.start_run(kind),
        }
    }

    /// A run was made ready, or not: its agent starts.
    pub(super) fn run_ready(&mut self, result: Result<Run, String>) {
        match result {
            Ok(run) => self.start_run_agent(run, None),
            Err(why) => self.show_warning(why),
        }
    }

    /// Start an agent for `run` on the project's AI review agent CLI, in a
    /// tab of the project's workspace on its home, else its first;
    /// `sent`: the comments its proposals were sent back with.
    fn start_run_agent(&mut self, mut run: Run, sent: Option<PathBuf>) {
        if self.project.as_deref() != Some(run.project.as_str()) {
            let name = (self.projects.project(&run.project)).map_or(&run.project, |p| &p.name);
            return self.show_warning(format!(
                "Show project {name} to start its {}",
                run.what().to_lowercase()
            ));
        }
        let Some(command) = self.run_command(&run.project) else {
            return self.show_warning(
                "No agent CLI that can be told what to do: install Claude Code, Codex or Cursor"
                    .into(),
            );
        };
        let folder = dir(run.id);
        let features: Vec<String> = (run.features.iter())
            .map(|slug| format!("- {slug}: {}", folder.join("features").join(slug).display()))
            .collect();
        let name =
            (self.projects.project(&run.project)).map_or(run.project.clone(), |p| p.name.clone());
        let vars: crate::features::prompts::render::Vars = [
            ("project.name", name),
            ("project.home", run.home.display().to_string()),
            ("run.data", folder.display().to_string()),
            ("run.features", features.join("\n")),
            (
                "run.comments",
                sent.map(|p| p.display().to_string()).unwrap_or_default(),
            ),
            ("proposal.path", path(run.id).display().to_string()),
            (
                "proposal.open",
                Some(open_path(run.id))
                    .filter(|p| p.is_file())
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let mut vars = vars;
        let home = self.skills_home();
        let skills = feature::skills::found(&home, &run.kind.skills()[1..]);
        vars.insert("skills".into(), feature::skills::listed(&home, &skills));
        let method = feature::skills::method(&home, run.kind.method());
        let skill_dir = (!method.is_empty() || !skills.is_empty()).then(|| home.clone());
        vars.extend(method);
        let template = match run.kind {
            RunKind::Retro => "retro-across",
            RunKind::Architecture => "architecture",
        };
        let text = match crate::features::prompts::render_builtin(template, &vars) {
            Ok(text) => text,
            Err(err) => {
                return self.show_error(format!("Couldn't write the agent's prompt: {err}"));
            }
        };
        run.agents += 1;
        let prompt = folder.join(format!("prompt-{}.md", run.agents));
        if let Err(err) = std::fs::write(&prompt, text) {
            return self.show_error(format!("Couldn't write the agent's prompt: {err}"));
        }
        let mut dirs = vec![folder.clone(), run.home.clone()];
        dirs.extend(skill_dir);
        let line = feature::agents::allowed_into(&command, &dirs);
        let line = feature::agents::with_prompt(
            &line,
            &format!("Read {} and follow it.", prompt.display()),
        );
        let dirs = self.workspaces.iter().map(|ws| ws.dir.as_path());
        let w = crate::features::workspace::workspace_on(dirs, &run.home).unwrap_or(0);
        let Some(pane) = self.new_tab_pane(w, &run.home, Some(line)) else {
            return;
        };
        if let Some((w, t)) = self.herdr_pane_place(&pane) {
            self.rename_tab(w, t, run.what().to_owned());
        }
        run.pane = Some(pane);
        if let Err(why) = save(&run) {
            self.show_error(why);
        }
    }

    /// The command of the agent a run of `project` starts: its AI review
    /// agent, else the first installed that can be told what to do.
    fn run_command(&self, project: &str) -> Option<String> {
        let picked = (self.projects.project(project))
            .and_then(|p| p.workflow.agents.get(&Stage::AiReview).cloned());
        let told = |c: &str| crate::agents::integrations::by_command(c).adds_dirs();
        let agents = &self.launcher.cli_agents;
        let named = (agents.iter())
            .find(|a| {
                picked
                    .as_deref()
                    .is_some_and(|n| a.name.eq_ignore_ascii_case(n))
            })
            .map(|a| a.command.as_str())
            .filter(|c| told(c));
        named
            .or_else(|| agents.iter().map(|a| a.command.as_str()).find(|c| told(c)))
            .map(str::to_owned)
    }

    /// Show the shown project's last run of `kind`'s proposals in a file's
    /// tab to review, one already open as it stands. What its agent changed
    /// in the home is looked at again first.
    pub(crate) fn review_run(&mut self, kind: RunKind) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let Some(mut run) = latest(&project, kind) else {
            return self.show_warning(format!("No {} yet", kind.what().to_lowercase()));
        };
        // shortcut: the home only, read on the UI thread; other repos of the
        // project aren't looked at. Upgrade if a team's agents write there.
        match status(&run.home) {
            Ok(now) => {
                let changed: Vec<String> = (now.into_iter())
                    .filter(|f| !run.before.contains(f))
                    .collect();
                if changed != run.changed {
                    run.changed = changed;
                    if let Err(why) = save(&run) {
                        self.show_error(why);
                    }
                }
            }
            Err(why) => tracing::warn!("git status of {}: {why}", run.home.display()),
        }
        let file = DocFile::Proposal(run.id);
        let text = match std::fs::read_to_string(path(run.id)) {
            Ok(text) => text,
            Err(_) => {
                return self.show_warning("Its agent hasn't written the proposals yet".into());
            }
        };
        let w = self.active_workspace;
        let open = self.doc_tab_in(w, file);
        self.close_panels_for_tab();
        let t = open.unwrap_or_else(|| {
            let doc = crate::features::stages::doc_review::proposal_doc(&run);
            let mode = crate::features::doc_tab::DocMode::opens_on(file, self.doc_wide());
            self.insert_doc_tab(w, doc, text, mode)
        });
        self.switch_workspace(w);
        self.switch_tab(t);
        self.refresh_pointer_focus();
    }

    /// Approve run `id`'s proposals: a team's are filed as issues, or made
    /// one of them made a feature, as the user picks; else one is.
    pub(crate) fn approve_run(&mut self, id: u64) {
        let Some(run) = load(id) else {
            return self.show_warning("That run is gone".into());
        };
        if run.done() {
            return self.show_warning(MADE.into());
        }
        // Some filed before one failed, or the umbrella did: the rest are.
        if !run.filed.is_empty() {
            return self.file_run(id);
        }
        let Some(found) = self.run_proposals(id) else {
            return;
        };
        let found = run.open(found);
        let team = match crate::projects::team::read(&run.home) {
            Ok(team) => team,
            Err(why) => return self.show_warning(why),
        };
        let Some(team) = team else {
            return self.run_feature(id);
        };
        let n = found.len();
        // Nothing proposed: its umbrella alone says what it read, so the
        // next run starts after it.
        if n == 0 {
            return self.ask_or(
                format!("File the {} umbrella issue?", run.what().to_lowercase()),
                match run.kind {
                    RunKind::Retro => {
                        "Its agent proposes nothing. The umbrella issue says what \
                                       the run read, so the next one starts after it."
                    }
                    RunKind::Architecture => {
                        "Its agent proposes nothing. The next review falls \
                                              due counted from the umbrella issue."
                    }
                }
                .to_owned(),
                None,
                "File umbrella",
                crate::ui::confirm::Then::FileRun(id),
            );
        }
        let issues = proposals::issues(n);
        self.ask_or(
            format!("File {issues} for the team?"),
            format!(
                "Each proposal becomes an issue labelled {}, for any teammate to start, with an \
                 umbrella issue saying what the run read. Make feature makes one of them a feature \
                 here instead.",
                team.ready_label
            ),
            Some(("Make feature", crate::ui::confirm::Then::RunFeature(id))),
            "File issues",
            crate::ui::confirm::Then::FileRun(id),
        );
    }

    /// Run `id`'s proposals, or `None`, said why.
    fn run_proposals(&mut self, id: u64) -> Option<Vec<Proposal>> {
        let Ok(text) = std::fs::read_to_string(path(id)) else {
            self.show_warning("Its agent hasn't written the proposals yet".into());
            return None;
        };
        if text.trim() == proposals::NONE {
            return Some(Vec::new());
        }
        match proposals::parse(&text) {
            Ok(found) => Some(found),
            Err(lacks) => {
                let lacks = lacks.join(", ");
                self.show_warning(format!("The proposals aren't whole yet: {lacks}"));
                None
            }
        }
    }

    /// File run `id`'s proposals for the team, those not filed yet, then
    /// its umbrella issue, assigned to me, off the thread.
    pub(crate) fn file_run(&mut self, id: u64) {
        let Some(run) = load(id) else {
            return self.show_warning("That run is gone".into());
        };
        if run.done() {
            return self.show_warning(MADE.into());
        }
        let Some(found) = self.run_proposals(id) else {
            return;
        };
        let found: Vec<Proposal> = run.open(found).into_iter().map(|(_, p)| p).collect();
        let rest = found.len().saturating_sub(run.filed.len());
        let linear = self.inbox.linear.clone();
        let what = match rest {
            0 => "its umbrella issue".to_owned(),
            n => proposals::issues(n),
        };
        self.toast(
            format!("Filing {what} for the team\u{2026}"),
            crate::ui::toast::Level::Info,
        );
        self.feature_work(None, move |_| {
            let footer = format!(
                "From gerdr's {} (run {}).",
                run.what().to_lowercase(),
                run.id
            );
            let before = run.filed.len().min(found.len());
            let (filed, mut failed) =
                super::retro::file_proposals(&run.home, linear.as_ref(), &found[before..], &footer);
            let mut umbrella_key = None;
            if failed.is_none() {
                let keys = (run.filed.iter().cloned()).chain(filed.iter().map(|f| f.key.clone()));
                let titled: Vec<(String, String)> =
                    keys.zip(found.iter().map(|p| p.title.clone())).collect();
                let (title, body) = umbrella(&run, &titled);
                match crate::projects::team::read(&run.home) {
                    Ok(Some(team)) => {
                        let conn = Conn {
                            tracker: &team.tracker,
                            root: &run.home,
                            linear: linear.as_ref(),
                        };
                        match conn.file(&title, &body, &[run.kind.label()], true) {
                            Ok(u) => umbrella_key = Some(u.key),
                            Err(why) => failed = Some(format!("the umbrella issue: {why}")),
                        }
                    }
                    Ok(None) => failed = Some("the project has no team settings".into()),
                    Err(why) => failed = Some(why),
                }
            }
            Done::RunFiled {
                id,
                filed,
                umbrella: umbrella_key,
                failed,
            }
        });
    }

    /// Run `id`'s proposals were filed, all or up to the one that failed:
    /// kept after those filed before, so asked again only the rest are.
    pub(super) fn run_filed(
        &mut self,
        id: u64,
        filed: Vec<Filed>,
        umbrella: Option<String>,
        failed: Option<String>,
    ) {
        let keys: Vec<String> = filed.iter().map(|f| f.key.clone()).collect();
        let Some(mut run) = load(id) else {
            return;
        };
        run.filed.extend(keys.iter().cloned());
        run.umbrella = umbrella.clone();
        if let Err(why) = save(&run) {
            self.show_error(why);
        }
        // The review just filed isn't due any more.
        if run.umbrella.is_some() && run.kind == RunKind::Architecture {
            self.inbox.issues.last.due = None;
        }
        match failed {
            None => {
                self.doc_done(&run.project, "", DocFile::Proposal(id));
                let under = umbrella.map_or(String::new(), |u| format!(" under {u}"));
                let text = match run.filed.is_empty() {
                    true => format!("Filed the umbrella issue{under}: nothing was proposed"),
                    false => format!("Filed {}{under} for the team", run.filed.join(", ")),
                };
                self.toast(text, crate::ui::toast::Level::Success);
            }
            Some(why) if run.filed.is_empty() => {
                self.show_warning(format!("Couldn't file the proposals: {why}"))
            }
            Some(why) => self.show_warning(format!(
                "Filed {}, then couldn't file the rest: {why}. Approve files the rest",
                run.filed.join(", ")
            )),
        }
    }

    /// Make one of run `id`'s proposals a feature: picked from a menu when
    /// it has more than one.
    pub(crate) fn run_feature(&mut self, id: u64) {
        let Some(run) = load(id) else {
            return self.show_warning("That run is gone".into());
        };
        if run.locked() {
            return self.show_warning(MADE.into());
        }
        let Some(found) = self.run_proposals(id) else {
            return;
        };
        let found = run.open(found);
        if let [(n, _)] = found[..] {
            return self.run_proposal_feature(id, n);
        }
        use crate::ui::menu::{MenuAction, MenuItem, MenuSpec};
        let mut items = vec![MenuItem::note("Make which proposal a feature?")];
        items.extend(
            (found.iter())
                .map(|(n, p)| MenuItem::new(&p.title, MenuAction::RunProposalFeature(id, *n))),
        );
        let area = self.content_rect();
        let anchor = smithay::utils::Rectangle::new(
            (area.loc.x + area.size.w / 2, area.loc.y + area.size.h / 3).into(),
            (0, 0).into(),
        );
        self.open_menu(MenuSpec { anchor, items });
        if let Some(menu) = self.ui.overlays.context_menu.as_mut() {
            menu.step_to_end(false);
        }
    }

    /// Make proposal `n` of run `id` a feature: the new feature dialog
    /// opens seeded with it as its brief.
    pub(crate) fn run_proposal_feature(&mut self, id: u64, n: usize) {
        let Some(run) = load(id) else {
            return self.show_warning("That run is gone".into());
        };
        if run.locked() {
            return self.show_warning(MADE.into());
        }
        let Some(found) = self.run_proposals(id) else {
            return;
        };
        let Some(one) = found.get(n).filter(|_| !run.features_made.contains_key(&n)) else {
            return self.show_warning("That proposal is gone or a feature already".into());
        };
        let seed = Seed {
            from: format!("the {}", run.what().to_lowercase()),
            idea: String::new(),
            issue: None,
            brief: Some(proposals::brief(std::slice::from_ref(one))),
            run: Some((id, n)),
        };
        self.open_seeded(Some(run.home.clone()), &one.title, seed);
    }

    /// A feature was made from proposal `n` of run `id`, as `slug`: the
    /// run is done once none is left.
    pub(super) fn run_made(&mut self, id: u64, n: usize, slug: &str) {
        let Some(mut run) = load(id) else {
            return;
        };
        run.features_made.insert(n, slug.to_owned());
        // Proposals it can't read now stay open: Approve says why.
        let none_left = (std::fs::read_to_string(path(id)).ok())
            .and_then(|text| proposals::parse(&text).ok())
            .is_some_and(|found| run.open(found).is_empty());
        if none_left {
            run.made = Some(made_list(&run));
        }
        if let Err(why) = save(&run) {
            self.show_error(why);
        }
        if run.done() {
            self.doc_done(&run.project, "", DocFile::Proposal(id));
        }
    }

    /// Send run `id`'s proposals back with `comments` (Markdown), kept in
    /// its folder: pasted into its agent while that still runs, else a new
    /// agent writes them again.
    pub(crate) fn send_back_run(&mut self, id: u64, comments: String) {
        let Some(run) = load(id) else {
            return self.show_warning("That run is gone".into());
        };
        if run.kept() {
            return self.show_warning(MADE.into());
        }
        let sent = dir(id).join(SENT);
        if let Err(err) = std::fs::write(&sent, comments) {
            return self.show_error(format!("Couldn't keep the comments: {err}"));
        }
        let told = run.pane.clone().and_then(|pane| {
            let values = [
                ("artifact.path", path(id).display().to_string()),
                ("comments.path", sent.display().to_string()),
            ];
            let values = values.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            let line = crate::features::prompts::render_builtin("send-back", &values).ok()?;
            let what = run.what();
            let then = crate::chat::LineFor::Said {
                log: None,
                done: format!("{what} sent back"),
                failed: format!("{what} couldn't be sent back"),
                success: Some(format!("Sent the {} back", what.to_lowercase())),
                doc: Some(DocFile::Proposal(id)),
            };
            self.tell_own_agent(&pane, line.trim(), then).ok()
        });
        if told.is_none() {
            self.doc_done(&run.project, "", DocFile::Proposal(id));
            self.start_run_agent(run, Some(sent));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retro_across_reads_whats_new_since_the_last() {
        let shipped: Vec<(u64, String)> = (1..=12).map(|i| (i * 10, format!("f{i}"))).collect();
        // The first one: the five newest.
        assert_eq!(
            pick(shipped.clone(), None),
            ["f12", "f11", "f10", "f9", "f8"]
        );
        // Since the last: what shipped after it, ten at the most.
        assert_eq!(pick(shipped.clone(), Some(95)), ["f12", "f11", "f10"]);
        assert_eq!(pick(shipped.clone(), Some(0)).len(), MOST);
        assert!(pick(shipped, Some(120)).is_empty());
    }

    #[test]
    fn the_umbrella_names_what_was_read_and_filed() {
        let run = Run {
            id: 1_795_850_000,
            project: "shop".into(),
            kind: RunKind::Retro,
            home: PathBuf::from("/w/shop"),
            features: vec!["dark-mode".into(), "csv".into()],
            agents: 1,
            pane: None,
            filed: Vec::new(),
            umbrella: None,
            made: None,
            features_made: BTreeMap::new(),
            before: Vec::new(),
            changed: Vec::new(),
        };
        let (title, body) = umbrella(&run, &[("#20".into(), "A lint".into())]);
        assert!(title.starts_with("Retro across features 2026-"), "{title}");
        assert!(body.contains("- dark-mode\n- csv\n"), "{body}");
        assert!(body.contains("- #20 A lint\n"), "{body}");
        // Proposing nothing, its umbrella still says what it read.
        let (_, none) = umbrella(&run, &[]);
        assert!(
            none.contains("- csv\n\nIssues:\n- none: it proposed nothing\n"),
            "{none}"
        );
        assert!(!run.done() && !run.locked());
        // Filed in part, it waits for the rest, its proposals kept as they are.
        let part = Run {
            filed: vec!["#20".into()],
            ..run.clone()
        };
        assert!(!part.done() && part.locked());
        let all = Run {
            umbrella: Some("#22".into()),
            ..part
        };
        assert!(all.done());
        let json = serde_json::to_string(&run).unwrap();
        assert_eq!(serde_json::from_str::<Run>(&json).unwrap(), run);
        let arch = Run {
            kind: RunKind::Architecture,
            features: Vec::new(),
            ..run
        };
        let (title, body) = umbrella(&arch, &[("#30".into(), "Merge the readers".into())]);
        assert!(title.starts_with("Architecture review 2026-"), "{title}");
        assert!(body.contains("- #30 Merge the readers\n"), "{body}");
        assert_eq!(arch.kind.label(), ARCHITECTURE_LABEL);
    }

    #[test]
    fn a_proposal_made_a_feature_leaves_the_rest_to_file_or_make() {
        let proposal = |title: &str| Proposal {
            title: title.into(),
            body: String::new(),
        };
        let mut run: Run = serde_json::from_str(
            r#"{"id":1,"project":"shop","kind":"architecture","home":"/w/shop"}"#,
        )
        .unwrap();
        run.features_made.insert(1, "merge-readers".into());
        let open = run.open(vec![proposal("A"), proposal("B"), proposal("C")]);
        let left: Vec<(usize, &str)> = open.iter().map(|(n, p)| (*n, &*p.title)).collect();
        assert_eq!(left, [(0, "A"), (2, "C")]);
        // The rest can still be made features or filed, but not written again.
        assert!(!run.done() && !run.locked() && run.kept());
        assert!(stands(Some(run.clone())).starts_with("made into feature merge-readers so far"));
        let (_, body) = umbrella(&run, &[("#30".into(), "A".into())]);
        assert!(body.contains("- #30 A\n"), "{body}");
        assert!(body.ends_with("- merge-readers\n"), "{body}");
        let json = serde_json::to_string(&run).unwrap();
        assert_eq!(serde_json::from_str::<Run>(&json).unwrap(), run);
    }

    #[test]
    fn the_architecture_review_falls_due_for_its_owner_only() {
        let arch = crate::projects::team::Architecture {
            every: 14,
            owner: "Alice".into(),
        };
        let day = 86_400;
        let alice = ["alice".to_owned()];
        // Not the owner: never due, whatever the dates.
        assert_eq!(due(&arch, &["bob".into()], None, 100 * day), None);
        // Never run: due at once.
        assert_eq!(due(&arch, &alice, None, 100 * day), Some(0));
        // Ran 10 days ago: not yet; 14 days on, due since then.
        assert_eq!(due(&arch, &alice, Some(90 * day), 100 * day), None);
        assert_eq!(
            due(&arch, &alice, Some(80 * day), 100 * day),
            Some(94 * day)
        );
    }

    #[test]
    fn a_runs_proposals_are_reviewed_from_its_own_folder() {
        let file = DocFile::Proposal(7);
        let any = Path::new("/a/feature/dir");
        assert_eq!(file.path(any), Some(path(7)));
        assert_eq!(file.comments(any), comments_path(7));
        assert!(path(7).ends_with("runs/7/proposals.md"));
        assert_eq!(file.name(), Some(FILE));
    }
}
