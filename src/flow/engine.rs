//! The flow (ADR 0014): the features and the work under way on them, the
//! agents' panes it makes in each project's herdr session, and its watch of
//! them there. The flow daemon runs it for every project in the project
//! list, whether or not a desktop shows it; until its code is all here, a
//! desktop runs it too, on the features it shows.
//!
//! herdr is behind `Herdr`, so the flow is tested without a server.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use super::{Act, Display, Level, Reply, State};
use crate::feature::Feature;
use crate::features::{FeatureJobs, Features};
use crate::{Theme, panes::herdr::AgentStatus};

/// What a session's poll found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Every pane there.
    pub panes: BTreeSet<String>,
    /// What herdr says each pane's agent does, by pane.
    pub agents: BTreeMap<String, AgentStatus>,
}

/// Where a new pane goes: the workspace on feature folder `dir` of herdr
/// session `session`, made and labelled `title` if there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place<'a> {
    pub session: &'a str,
    pub dir: &'a Path,
    pub title: &'a str,
}

/// The engine's herdr: the project sessions' servers.
pub trait Herdr: Send {
    /// A new tab of `at`, its shell in `cwd` running `command`, with
    /// `display`'s environment: its pane. Starts the session if it isn't
    /// running.
    fn open(
        &mut self,
        at: &Place,
        cwd: &Path,
        command: &str,
        display: &Display,
    ) -> Result<String, String>;
    /// What runs in `session` now; `None` if it isn't running.
    fn seen(&mut self, session: &str) -> Result<Option<Seen>, String>;
    /// Close `pane` of `session`.
    fn close(&mut self, session: &str, pane: &str) -> Result<(), String>;
}

/// What the flow wants of the desktops: to tell the user something, or show
/// an agent. A desktop running the flow does it once its event is through
/// (`Gerdr::engine_said`).
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Say {
        text: String,
        level: crate::ui::toast::Level,
        button: Option<(String, crate::ui::menu::MenuAction)>,
    },
    Focus(crate::agents::AgentKey),
    /// Put the feature tab's cursor back on the stage the feature is at.
    CursorToCurrent {
        project: String,
        slug: String,
    },
    /// Save the feature: a desktop saves through the daemon.
    Save {
        project: String,
        slug: String,
    },
}

/// How often the engine asks the sessions what runs.
pub const POLL: Duration = Duration::from_secs(1);

/// How often the project list is read again.
const PROJECTS_AGAIN: Duration = Duration::from_secs(10);

/// The flow of every project.
pub struct Engine {
    /// The features, by project.
    pub features: Features,
    /// The work under way on them.
    pub jobs: FeatureJobs,
    /// The projects gerdr knows, and what it remembers of them.
    pub projects: crate::projects::Store,
    /// The agent CLIs installed, as the launcher found them.
    pub cli_agents: Vec<crate::agents::cli::CliAgent>,
    /// The skills feature stages name, from the config file's `[skills]`.
    pub skills: crate::feature::skills::Settings,
    herdr: Box<dyn Herdr>,
    /// The last desktop's display, for the panes made.
    display: Option<Display>,
    /// When the project list was last read from disk, for an engine that
    /// reads it itself (the daemon's); a desktop's keeps its own.
    projects_read: Option<Option<Instant>>,
    /// What each running session was last seen to hold, by session.
    seen: BTreeMap<String, Seen>,
    /// What the desktops are to do, in order.
    pub out: Vec<Effect>,
}

impl Engine {
    pub fn new(herdr: Box<dyn Herdr>) -> Self {
        Self {
            features: Features::default(),
            jobs: FeatureJobs::default(),
            projects: crate::projects::Store::default(),
            cli_agents: Vec::new(),
            skills: Default::default(),
            herdr,
            display: None,
            projects_read: None,
            seen: BTreeMap::new(),
            out: Vec::new(),
        }
    }

    /// Feature `slug` of `project`.
    pub fn feature(&self, project: &str, slug: &str) -> Option<&Feature> {
        self.features.feature(project, slug)
    }

    /// Feature `slug` of `project`, to change: only this machine's own.
    pub fn feature_mut(&mut self, project: &str, slug: &str) -> Option<&mut Feature> {
        self.features.feature_mut(project, slug)
    }

    /// Save feature `slug` of `project` as it is now.
    pub fn save_feature(&mut self, project: &str, slug: &str) {
        let save = Effect::Save {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        if !self.out.contains(&save) {
            self.out.push(save);
        }
    }

    /// What the latest read of feature `slug`'s code found, if one is back.
    pub(crate) fn feature_reading(
        &self,
        project: &str,
        slug: &str,
    ) -> Option<&crate::feature::patch::Reading> {
        self.features.feature_reading(project, slug)
    }

    /// The latest probe of feature `slug`, if one is back.
    pub(crate) fn last_probe(
        &self,
        project: &str,
        slug: &str,
    ) -> Option<&crate::feature::ship::Probe> {
        self.features.last_probe(project, slug)
    }

    /// The acceptance criteria of feature `slug`'s brief, as last read.
    pub(crate) fn criteria(
        &self,
        project: &str,
        slug: &str,
    ) -> &[crate::feature::manual::Criterion] {
        self.features.criteria(project, slug)
    }

    /// Put the feature tab's cursor on the stage feature `slug` is at.
    pub fn feature_cursor_to_current_of(&mut self, project: &str, slug: &str) {
        self.out.push(Effect::CursorToCurrent {
            project: project.to_owned(),
            slug: slug.to_owned(),
        });
    }

    pub fn toast_with(
        &mut self,
        text: String,
        level: crate::ui::toast::Level,
        button: Option<(String, crate::ui::menu::MenuAction)>,
    ) {
        self.out.push(Effect::Say {
            text,
            level,
            button,
        });
    }

    pub fn show_notice(&mut self, text: String) {
        self.toast_with(text, crate::ui::toast::Level::Info, None);
    }

    pub fn show_success(&mut self, text: String) {
        self.toast_with(text, crate::ui::toast::Level::Success, None);
    }

    pub fn show_warning(&mut self, text: String) {
        self.toast_with(text, crate::ui::toast::Level::Warning, None);
    }

    pub fn show_error(&mut self, text: String) {
        self.toast_with(text, crate::ui::toast::Level::Error, None);
    }

    pub fn focus_agent(&mut self, key: &crate::agents::AgentKey) {
        self.out.push(Effect::Focus(key.clone()));
    }

    /// A desktop said hello with its display.
    pub fn display(&mut self, display: Display) {
        self.display = Some(display);
    }

    /// An engine that reads the project list from disk itself, now and
    /// then: the daemon's.
    pub fn reading_projects(herdr: Box<dyn Herdr>) -> Self {
        Self {
            projects_read: Some(None),
            ..Self::new(herdr)
        }
    }

    /// Project `project`'s herdr session.
    fn session(&mut self, project: &str) -> Option<String> {
        if let Some(read) = self.projects_read
            && read.is_none_or(|t| t.elapsed() >= PROJECTS_AGAIN)
        {
            self.projects = crate::projects::Store::load().0;
            self.projects_read = Some(Some(Instant::now()));
        }
        Some(self.projects.project(project)?.session.clone())
    }

    /// Do `act` to feature `slug` of `project`, held in `state`.
    pub fn command(&mut self, state: &mut State, project: &str, slug: &str, act: Act) -> Reply {
        let held = state.held.get(project).and_then(|p| p.get(slug));
        if held.is_none()
            && let Err(why) = state.load(project)
        {
            return refused(why, Level::Error);
        }
        if state.feature(project, slug).is_none() {
            return refused(format!("No feature {slug} in {project}"), Level::Warning);
        }
        match act {
            Act::Start { .. } | Act::Resume { .. } | Act::Send { .. } => refused(
                "This isn't run by the flow daemon yet".into(),
                Level::Warning,
            ),
        }
    }

    /// Ask every session that has an agent of `features` in it what runs
    /// there.
    pub fn poll<'a>(&mut self, features: impl IntoIterator<Item = &'a Feature>) {
        let projects: BTreeSet<String> = (features.into_iter())
            .filter(|f| f.runs.values().any(|r| r.pane.is_some()))
            .map(|f| f.project.clone())
            .collect();
        let sessions: BTreeSet<String> =
            (projects.iter()).filter_map(|p| self.session(p)).collect();
        self.seen.retain(|s, _| sessions.contains(s));
        for session in sessions {
            match self.herdr.seen(&session) {
                Ok(Some(seen)) => {
                    self.seen.insert(session, seen);
                }
                Ok(None) => {
                    self.seen.remove(&session);
                }
                // Not known now: it stays as last seen.
                Err(err) => tracing::debug!("flow: polling {session}: {err}"),
            }
        }
    }

    /// What herdr says of `pane` of project `project`'s session: its
    /// agent's status, if known, and whether the pane is there.
    pub fn pane_state(&self, project: &str, pane: &str) -> (Option<AgentStatus>, bool) {
        let session = self.projects.project(project).map(|p| &p.session);
        let Some(seen) = session.and_then(|s| self.seen.get(s)) else {
            return (None, false);
        };
        let status = seen.agents.get(pane).copied();
        (status, status.is_some() || seen.panes.contains(pane))
    }

    /// Open a tab of `feature`'s workspace running `command`: its pane.
    pub fn open_feature_tab(
        &mut self,
        feature: &Feature,
        cwd: &Path,
        command: &str,
    ) -> Result<String, String> {
        let (project, dir, title) = (&feature.project, &feature.dir, &feature.title);
        let session = self.session(project).ok_or("its project is gone")?;
        let display = self
            .display
            .clone()
            .ok_or("no gerdr told its display yet")?;
        let at = Place {
            session: &session,
            dir,
            title,
        };
        self.herdr.open(&at, cwd, command, &display)
    }
}

fn refused(why: String, level: Level) -> Reply {
    Reply::Refused { why, level }
}

/// The project sessions' herdr servers, connected as needed.
#[derive(Default)]
pub struct Sessions {
    open: HashMap<String, crate::panes::herdr::Herdr>,
}

impl Sessions {
    /// The server of `session`: one already connected, else one there.
    fn connected(&mut self, session: &str) -> Option<&mut crate::panes::herdr::Herdr> {
        if !self.open.contains_key(session) {
            let socket = crate::panes::herdr::socket_path(session);
            let herdr = crate::panes::herdr::Herdr::connect(&socket).ok()?;
            self.open.insert(session.to_owned(), herdr);
        }
        self.open.get_mut(session)
    }
}

impl Herdr for Sessions {
    fn open(
        &mut self,
        at: &Place,
        cwd: &Path,
        command: &str,
        display: &Display,
    ) -> Result<String, String> {
        let theme = if display.dark {
            Theme::Dark
        } else {
            Theme::Light
        };
        let wayland = std::ffi::OsString::from(&display.wayland);
        let x = display.x.as_ref().map(std::ffi::OsString::from);
        if self.connected(at.session).is_none() {
            let (herdr, _) = crate::panes::herdr::Herdr::connect_or_start(
                at.session,
                &wayland,
                x.as_deref(),
                theme,
            )?;
            self.open.insert(at.session.to_owned(), herdr);
        }
        let herdr = (self.open.get_mut(at.session)).ok_or("herdr went away")?;
        let env = herdr.pane_env(&wayland, x.as_deref(), theme);
        let workspaces = herdr.workspace_list()?;
        let found = (workspaces.iter()).find(|w| w.dir().as_deref() == Some(at.dir));
        let pane = match found {
            Some(w) => herdr.tab_create(&w.workspace_id, cwd, &env),
            None => herdr.workspace_create(at.dir, at.title, false, &env),
        };
        let pane = match pane {
            Ok(pane) => pane,
            Err(err) => {
                // A server gone stale is connected anew next time.
                self.open.remove(at.session);
                return Err(err);
            }
        };
        let socket = herdr.socket().to_path_buf();
        let run = Some((cwd.to_path_buf(), Some(command.to_owned())));
        let opened_in = pane.cwd.clone().unwrap_or_else(|| cwd.to_path_buf());
        let prep = crate::panes::prepare::Prep::new_pane(
            pane.pane_id.clone(),
            opened_in,
            at.dir.to_path_buf(),
            Default::default(),
            run,
        );
        crate::panes::prepare::spawn_prepare(socket, vec![prep]);
        Ok(pane.pane_id)
    }

    fn seen(&mut self, session: &str) -> Result<Option<Seen>, String> {
        let Some(herdr) = self.connected(session) else {
            return Ok(None);
        };
        let polled = (|| {
            let mut seen = Seen::default();
            for agent in herdr.agent_list()? {
                seen.agents.insert(agent.pane_id, agent.agent_status);
            }
            for w in herdr.workspace_list()? {
                for pane in herdr.pane_list(&w.workspace_id)? {
                    seen.panes.insert(pane.pane_id);
                }
            }
            Ok(seen)
        })();
        if polled.is_err() {
            self.open.remove(session);
        }
        polled.map(Some)
    }

    fn close(&mut self, session: &str, pane: &str) -> Result<(), String> {
        let herdr = self.connected(session).ok_or("herdr isn't running")?;
        herdr.pane_close(pane)
    }
}

/// A herdr in memory, for the tests: what was opened, closed and seen.
#[cfg(test)]
#[derive(Default)]
pub struct Fake {
    pub opened: std::sync::Arc<std::sync::Mutex<Vec<(String, PathBuf, String)>>>,
    pub sessions: std::sync::Arc<std::sync::Mutex<BTreeMap<String, Seen>>>,
}

#[cfg(test)]
impl Herdr for Fake {
    fn open(
        &mut self,
        at: &Place,
        cwd: &Path,
        command: &str,
        _: &Display,
    ) -> Result<String, String> {
        let mut opened = self.opened.lock().unwrap();
        let pane = format!("p{}", opened.len() + 1);
        opened.push((at.session.to_owned(), cwd.to_path_buf(), command.to_owned()));
        let mut sessions = self.sessions.lock().unwrap();
        (sessions.entry(at.session.to_owned()).or_default())
            .panes
            .insert(pane.clone());
        Ok(pane)
    }

    fn seen(&mut self, session: &str) -> Result<Option<Seen>, String> {
        Ok(self.sessions.lock().unwrap().get(session).cloned())
    }

    fn close(&mut self, session: &str, pane: &str) -> Result<(), String> {
        let mut sessions = self.sessions.lock().unwrap();
        let seen = sessions.get_mut(session).ok_or("not running")?;
        seen.panes.remove(pane);
        seen.agents.remove(pane);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::{Feature, Stage, agents::StageRun};

    fn engine(root: &Path) -> (Engine, Fake) {
        let fake = Fake::default();
        let herdr = Fake {
            opened: fake.opened.clone(),
            sessions: fake.sessions.clone(),
        };
        let mut engine = Engine::new(Box::new(herdr));
        engine.projects.projects.push(crate::projects::Project {
            id: "p".into(),
            name: "P".into(),
            session: "gerdr-p".into(),
            created: 0,
            last_used: 0,
            state: crate::projects::RunState::Kept,
            workspaces: Vec::new(),
            before_start: String::new(),
            after_stop: String::new(),
            tickets: Vec::new(),
            workflow: Default::default(),
            shared_base: None,
        });
        let _ = root;
        (engine, fake)
    }

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-engine-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_poll_asks_only_sessions_with_an_agent_and_tells_its_panes() {
        let root = root("poll");
        let (mut engine, fake) = engine(&root);
        let mut f = Feature {
            project: "p".into(),
            slug: "a".into(),
            ..Default::default()
        };
        engine.poll([&f]);
        assert_eq!(engine.pane_state("p", "p1"), (None, false));
        let seen = Seen {
            panes: ["p1".into()].into(),
            agents: [("p1".into(), AgentStatus::Working)].into(),
        };
        fake.sessions.lock().unwrap().insert("gerdr-p".into(), seen);
        engine.poll([&f]);
        // No run has a pane: the session isn't asked.
        assert_eq!(engine.pane_state("p", "p1"), (None, false));
        f.runs.insert(
            Stage::Plan,
            StageRun {
                pane: Some("p1".into()),
                ..Default::default()
            },
        );
        engine.poll([&f]);
        assert_eq!(
            engine.pane_state("p", "p1"),
            (Some(AgentStatus::Working), true)
        );
        assert_eq!(engine.pane_state("p", "p2"), (None, false));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_feature_tab_opens_in_the_projects_session_once_a_display_is_known() {
        let root = root("open");
        let (mut engine, fake) = engine(&root);
        let f = Feature {
            project: "p".into(),
            slug: "a".into(),
            dir: root.join("a"),
            ..Default::default()
        };
        let dir = root.join("a");
        let none = engine.open_feature_tab(&f, &dir, "claude");
        assert!(none.is_err(), "{none:?}");
        engine.display(Display::default());
        let pane = engine.open_feature_tab(&f, &dir, "claude").unwrap();
        assert_eq!(pane, "p1");
        let opened = fake.opened.lock().unwrap().clone();
        assert_eq!(opened, [("gerdr-p".into(), dir, "claude".into())]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_command_on_a_feature_not_there_is_refused() {
        let root = root("refused");
        let (mut engine, _) = engine(&root);
        let mut state = State::new(Some(root.clone()), 1);
        let act = Act::Start {
            stage: Stage::Plan,
            fresh: false,
        };
        let Reply::Refused { why, .. } = engine.command(&mut state, "p", "nope", act) else {
            panic!();
        };
        assert!(why.contains("nope"), "{why}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
