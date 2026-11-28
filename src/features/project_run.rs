//! A project run: an agent's work of no one feature, for the team. The retro
//! across features reads the records the team's features left in git
//! (`feature::record`) since the last one and proposes what would stop
//! what repeats in them. Like a feature's retro, it writes proposals
//! (`feature::proposals`), reviewed in a file's tab (`DocFile::Proposal`):
//! approved, a team files them as issues, with an umbrella issue saying
//! what the run read, which is also where the next run starts from; or they
//! become one feature.
//!
//! Each run keeps its files under `<data>/runs/<id>/`, its id the second it
//! started.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::*;
use crate::{
    feature::proposals::{self, Proposal},
    tracker::{Conn, Filed, RETRO_LABEL},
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
pub(crate) enum RunKind {
    Retro,
}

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
    /// The issues its proposals were filed as, the first ones, so far; then
    /// its umbrella's key, once all were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filed: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub umbrella: Option<String>,
    /// The feature its proposals were made into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<String>,
}

impl Run {
    /// Its proposals were filed, with their umbrella, or made into a
    /// feature.
    pub fn done(&self) -> bool {
        self.umbrella.is_some() || self.made.is_some()
    }

    /// Its proposals can't change: done, or some filed already.
    pub fn locked(&self) -> bool {
        self.done() || !self.filed.is_empty()
    }

    /// What it is, as titles say it.
    pub fn what(&self) -> &'static str {
        match self.kind {
            RunKind::Retro => "Retro across features",
        }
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
    match load(id) {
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
        _ => "Approve files its proposals as issues for the team, or makes a feature".into(),
    }
}

/// Why run `id`'s proposals can't be edited now. None: they can.
pub(crate) fn locked(id: u64) -> Option<&'static str> {
    load(id).filter(Run::locked).map(|_| MADE)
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

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|err| format!("git: {err}"))?;
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        false => Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
    }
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
    if let Err(why) = git(home, &["fetch", "-q", "origin"]) {
        tracing::warn!("fetching origin into {}: {why}", home.display());
    }
    let rev = git(home, &["rev-parse", "--abbrev-ref", "@{upstream}"])
        .map(|r| r.trim().to_owned())
        .unwrap_or_else(|_| "HEAD".into());
    let listed = git(
        home,
        &[
            "ls-tree",
            "-r",
            "--name-only",
            &rev,
            "--",
            crate::feature::record::DIR,
        ],
    )?;
    let mut out = Vec::new();
    for file in listed.lines().filter(|l| l.ends_with("/record.json")) {
        let Some(folder) = file.strip_suffix("/record.json") else {
            continue;
        };
        let slug = folder.rsplit('/').next().unwrap_or_default().to_owned();
        let record = git(home, &["show", &format!("{rev}:{file}")])?;
        let shipped = (serde_json::from_str::<serde_json::Value>(&record).ok())
            .and_then(|v| v["shipped"].as_u64())
            .unwrap_or(0);
        let brief = git(home, &["show", &format!("{rev}:{folder}/brief.md")]).ok();
        out.push(Read {
            slug,
            record,
            brief,
            shipped,
        });
    }
    Ok(out)
}

/// A new retro across project `project`'s features, in its home `home`:
/// the records since the last one read and kept in its folder. Blocks.
fn prepare(
    project: String,
    home: PathBuf,
    linear: Option<crate::config::Linear>,
) -> Result<Run, String> {
    let team = crate::team::read(&home)?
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
    if picked.is_empty() {
        return Err(match last {
            Some(l) => format!(
                "No feature has shipped a record since the last retro across features ({})",
                l.key
            ),
            None => "No feature has shipped a record yet: they come with the team's ships".into(),
        });
    }
    let id = crate::feature::now();
    let folder = dir(id);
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
    let run = Run {
        id,
        project,
        kind: RunKind::Retro,
        home,
        features: picked,
        agents: 0,
        filed: Vec::new(),
        umbrella: None,
        made: None,
    };
    save(&run)?;
    Ok(run)
}

/// The umbrella issue of `run`, `filed` its proposals' issues (key,
/// title): its title and body.
fn umbrella(run: &Run, filed: &[(String, String)]) -> (String, String) {
    let days = (run.id / 86_400) as i64;
    let (y, m, d) = crate::ai_work::locate::civil(days);
    let title = format!("{} {y}-{m:02}-{d:02}", run.what());
    let mut body = String::from(
        "What gerdr's retro across features read, and the issues it filed.\n\nFeatures:\n",
    );
    for slug in &run.features {
        body.push_str(&format!("- {slug}\n"));
    }
    body.push_str("\nIssues:\n");
    for (key, title) in filed {
        body.push_str(&format!("- {key} {title}\n"));
    }
    (title, body)
}

impl Gerdr {
    /// The Features menu's rows of the retro across features: there only
    /// for a project of a team; Review once its last one has proposals
    /// not filed nor made a feature.
    pub(crate) fn cross_retro_items(&self) -> Vec<crate::menu::MenuItem> {
        use crate::menu::{MenuAction, MenuItem};
        let (Some(project), Some(home)) = (self.project.as_deref(), self.project_home()) else {
            return Vec::new();
        };
        if !home.join(crate::team::FILE).is_file() {
            return Vec::new();
        }
        let mut items = vec![MenuItem::new(
            "Retro across features",
            MenuAction::CrossRetro,
        )];
        let waiting =
            latest(project, RunKind::Retro).filter(|run| !run.done() && path(run.id).is_file());
        if waiting.is_some() {
            items.push(MenuItem::new(
                "Review retro across features",
                MenuAction::ReviewCrossRetro,
            ));
        }
        items
    }

    /// Start a retro across the shown project's features: the team's
    /// records since the last one read off the thread, then its agent.
    pub(crate) fn start_cross_retro(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let Some(home) = self.project_home() else {
            return self.show_warning("Add a workspace with a folder to run a retro in".into());
        };
        let linear = self.inbox.linear.clone();
        self.toast(
            "Reading the team's records\u{2026}".into(),
            crate::toast::Level::Info,
        );
        self.feature_work(None, move |_| Done::RunReady {
            result: prepare(project, home, linear),
        });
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
        let vars: crate::prompts::render::Vars = [
            ("project.name", name),
            ("project.home", run.home.display().to_string()),
            ("run.data", folder.display().to_string()),
            ("run.features", features.join("\n")),
            (
                "run.comments",
                sent.map(|p| p.display().to_string()).unwrap_or_default(),
            ),
            ("proposal.path", path(run.id).display().to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let text = match crate::prompts::render_builtin("retro-across", &vars) {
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
        let line = feature::agents::allowed_into(&command, &[folder.clone(), run.home.clone()]);
        let line = feature::agents::with_prompt(
            &line,
            &format!("Read {} and follow it.", prompt.display()),
        );
        let dirs = self.workspaces.iter().map(|ws| ws.dir.as_path());
        let w = crate::feature_workspace::workspace_on(dirs, &run.home).unwrap_or(0);
        let Some(pane) = self.new_tab_pane(w, &run.home, Some(line)) else {
            return;
        };
        if let Some((w, t)) = self.herdr_pane_place(&pane) {
            self.rename_tab(w, t, run.what().to_owned());
        }
        if let Err(why) = save(&run) {
            self.show_error(why);
        }
    }

    /// The command of the agent a run of `project` starts: its AI review
    /// agent, else the first installed that can be told what to do.
    fn run_command(&self, project: &str) -> Option<String> {
        let picked = (self.projects.project(project))
            .and_then(|p| p.workflow.agents.get(&Stage::AiReview).cloned());
        let told = |c: &str| crate::integrations::by_command(c).adds_dirs();
        let agents = &self.launcher.cli_agents;
        let named = (agents.iter())
            .find(|a| {
                picked
                    .as_deref()
                    .is_some_and(|n| a.name.eq_ignore_ascii_case(n))
            })
            .and_then(|a| a.command())
            .filter(|c| told(c));
        named
            .or_else(|| agents.iter().filter_map(|a| a.command()).find(|c| told(c)))
            .map(str::to_owned)
    }

    /// Show `project`'s last retro across features' proposals in a file's
    /// tab to review, one already open as it stands.
    pub(crate) fn review_cross_retro(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let Some(run) = latest(&project, RunKind::Retro) else {
            return self.show_warning("No retro across features yet".into());
        };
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
            let doc = crate::doc_review::proposal_doc(&run);
            let mode = crate::doc_tab::DocMode::opens_on(file, self.doc_wide());
            self.insert_doc_tab(w, doc, text, mode)
        });
        self.switch_workspace(w);
        self.switch_tab(t);
        self.refresh_pointer_focus();
    }

    /// Approve run `id`'s proposals: a team's are filed as issues, or made
    /// one feature, as the user picks; else they are made one feature.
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
        let team = match crate::team::read(&run.home) {
            Ok(team) => team,
            Err(why) => return self.show_warning(why),
        };
        let Some(team) = team else {
            return self.run_feature(id);
        };
        let n = found.len();
        let issues = proposals::issues(n);
        self.ask_or(
            format!("File {issues} for the team?"),
            format!(
                "Each proposal becomes an issue labelled {}, for any teammate to start, with an \
                 umbrella issue saying what the run read. Make feature makes them one feature \
                 here instead.",
                team.ready_label
            ),
            Some(("Make feature", crate::confirm::Then::RunFeature(id))),
            "File issues",
            crate::confirm::Then::FileRun(id),
        );
    }

    /// Run `id`'s proposals, or `None`, said why.
    fn run_proposals(&mut self, id: u64) -> Option<Vec<Proposal>> {
        let Ok(text) = std::fs::read_to_string(path(id)) else {
            self.show_warning("Its agent hasn't written the proposals yet".into());
            return None;
        };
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
        let rest = found.len().saturating_sub(run.filed.len());
        let linear = self.inbox.linear.clone();
        let what = match rest {
            0 => "its umbrella issue".to_owned(),
            n => proposals::issues(n),
        };
        self.toast(
            format!("Filing {what} for the team\u{2026}"),
            crate::toast::Level::Info,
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
                match crate::team::read(&run.home) {
                    Ok(Some(team)) => {
                        let conn = Conn {
                            tracker: &team.tracker,
                            root: &run.home,
                            linear: linear.as_ref(),
                        };
                        match conn.file(&title, &body, &[RETRO_LABEL], true) {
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
        match failed {
            None => {
                self.doc_done(&run.project, "", DocFile::Proposal(id));
                let under = umbrella.map_or(String::new(), |u| format!(" under {u}"));
                self.toast(
                    format!("Filed {}{under} for the team", run.filed.join(", ")),
                    crate::toast::Level::Success,
                );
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

    /// Make run `id`'s proposals one feature: the new feature dialog opens
    /// seeded with them as its brief.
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
        let title = match &found[..] {
            [one] => one.title.clone(),
            _ => run.what().to_owned(),
        };
        let seed = Seed {
            from: format!("the {}", run.what().to_lowercase()),
            idea: String::new(),
            issue: None,
            brief: Some(proposals::brief(&found)),
            run: Some(id),
        };
        self.open_seeded(Some(run.home.clone()), &title, seed);
    }

    /// A feature was made from run `id`'s proposals, as `slug`.
    pub(super) fn run_made(&mut self, id: u64, slug: &str) {
        let Some(mut run) = load(id) else {
            return;
        };
        run.made = Some(slug.to_owned());
        if let Err(why) = save(&run) {
            self.show_error(why);
        }
        self.doc_done(&run.project, "", DocFile::Proposal(id));
    }

    /// Send run `id`'s proposals back with `comments` (Markdown): a new
    /// agent writes them again.
    pub(crate) fn send_back_run(&mut self, id: u64, comments: String) {
        let Some(run) = load(id) else {
            return self.show_warning("That run is gone".into());
        };
        if run.locked() {
            return self.show_warning(MADE.into());
        }
        let sent = dir(id).join(SENT);
        if let Err(err) = std::fs::write(&sent, comments) {
            return self.show_error(format!("Couldn't keep the comments: {err}"));
        }
        self.doc_done(&run.project, "", DocFile::Proposal(id));
        self.start_run_agent(run, Some(sent));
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
            filed: Vec::new(),
            umbrella: None,
            made: None,
        };
        let (title, body) = umbrella(&run, &[("#20".into(), "A lint".into())]);
        assert!(title.starts_with("Retro across features 2026-"), "{title}");
        assert!(body.contains("- dark-mode\n- csv\n"), "{body}");
        assert!(body.contains("- #20 A lint\n"), "{body}");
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
