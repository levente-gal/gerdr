//! Keeping the code graphs of features up to date (see `feature::graph`, ADR
//! 0044): seen to when a feature is made, when its repositories change, when
//! Verify starts and when a stage's agent starts, all through
//! `ensure_feature_graphs`. A new agent waits for it, `START_WAIT` at most. It
//! shows in the tasks panel; taking a folder down stops it first.

#[cfg(feature = "desktop")]
mod desktop;

use crate::flow::Done;
use std::{path::PathBuf, sync::Arc};

use crate::{
    feature::{Stage, Status, graph, run::START_WAIT, store},
    features::{Busy, Job, short_folder},
};

/// The problems list's source for a missing graphify.
const PROBLEM: &str = "graphify";

/// Stop `graphs` and wait until they ended. Blocks: off the UI thread.
pub(crate) fn stop_graphs(graphs: Option<Arc<graph::Run>>) {
    if let Some(run) = graphs {
        run.stop_and_wait();
    }
}

/// What the toast says of the git exclude files `excludes` that changed: a
/// project's many repositories' whole paths would cut each other off.
fn excluded_text(excludes: &[PathBuf]) -> Option<String> {
    let out = graph::OUT_DIR;
    match excludes {
        [] => None,
        [one] => Some(format!("Added /{out}/ to {}", short_folder(one))),
        many => Some(format!(
            "Added /{out}/ to the git exclude files of {} repositories",
            many.len()
        )),
    }
}

/// What the toast says of the ignore files linked in from the project.
fn linked_text(linked: &[PathBuf]) -> Option<String> {
    match linked {
        [] => None,
        [one] => Some(format!(
            "Linked {} to the project's copy, kept out of git",
            short_folder(one)
        )),
        many => Some(format!(
            "Linked {} .graphifyignore files to the project's copies, kept out of git",
            many.len()
        )),
    }
}

impl crate::flow::engine::Engine {
    /// Bring the code graphs of open feature `slug` up to date off the
    /// thread, if its projects keep graphs: graphify runs only for one whose
    /// code changed. Whether one is being seen to now: a build already
    /// running does for this one too, as it looks at the code again at its
    /// end.
    pub(crate) fn ensure_feature_graphs(&mut self, project: &str, slug: &str) -> bool {
        let Some(feature) = (self.feature(project, slug)).filter(|f| f.status == Status::Open)
        else {
            return false;
        };
        if self.busy_with(project, slug, Job::Graph).is_some() {
            return true;
        }
        let folders = graph::folders(feature);
        if folders.is_empty() {
            return false;
        }
        let title = feature.title.clone();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Graph,
            repo: None,
            what: format!("Updating the code graph of \u{201c}{title}\u{201d}"),
        };
        let log = store::dir(None, project, slug).join("graph.log");
        let run = Arc::new(graph::Run::default());
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.graphs.insert(key, run.clone());
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            let built = graph::build(&folders, &slug, &log, &run);
            Done::Graphed {
                project,
                slug,
                title,
                folders,
                built,
            }
        });
        true
    }

    /// A build of feature `slug`'s code graphs, of `folders`, ended: what it
    /// changed and what stands in the way is said, and the agents that
    /// waited for it start, whatever came of it.
    pub(crate) fn feature_graphs_built(
        &mut self,
        (project, slug): (&str, &str),
        title: &str,
        folders: &[graph::Folder],
        built: graph::Built,
    ) {
        self.unbusy(project, slug, Job::Graph);
        let key = (project.to_owned(), slug.to_owned());
        self.jobs.graphs.remove(&key);
        if let Some(text) = excluded_text(&built.excludes) {
            self.show_success(text);
        }
        if let Some(text) = linked_text(&built.linked) {
            self.show_success(text);
        }
        // Its folder is being taken down: no agent starts in it.
        if built.stopped {
            for stage in self.graph_waits(project, slug) {
                self.end_graph_wait(project, slug, stage);
            }
            return;
        }
        if built.missing {
            let text = "graphify isn't on PATH, so features get no code graph";
            crate::problems::report(PROBLEM, text);
            // Each stage would say it again.
            if !std::mem::replace(&mut self.jobs.graphify_told, true) {
                self.show_warning(text.into());
            }
        } else {
            crate::problems::clear(PROBLEM);
            if let Some(why) = built.failed {
                tracing::warn!("building the code graph of {project}/{slug}: {why}");
                self.show_warning(format!(
                    "Couldn't build the code graph of \u{201c}{title}\u{201d}: {why}"
                ));
            }
            // Its repositories changed meanwhile: it read the old ones.
            let changed = (self.feature(project, slug))
                .is_some_and(|f| graph::folders(f).as_slice() != folders);
            if changed && self.ensure_feature_graphs(project, slug) {
                return;
            }
        }
        for stage in self.graph_waits(project, slug) {
            self.start_after_graph(project, slug, stage);
        }
    }

    /// The stages of feature `slug` whose agent waits for the code graph.
    fn graph_waits(&self, project: &str, slug: &str) -> Vec<Stage> {
        (self.feature(project, slug).into_iter())
            .flat_map(|f| &f.runs)
            .filter(|(_, r)| r.awaits_graph().is_some())
            .map(|(stage, _)| *stage)
            .collect()
    }

    /// `stage`'s start of feature `slug` waits for the graph no more. Whether
    /// its agent is still to start.
    fn end_graph_wait(&mut self, project: &str, slug: &str, stage: Stage) -> bool {
        let Some(f) = self.feature_mut(project, slug) else {
            return false;
        };
        let open = f.status == Status::Open;
        let Some(r) = f.runs.get_mut(&stage) else {
            return false;
        };
        r.starting = None;
        let starts = open && r.unsent();
        self.save_feature(project, slug);
        starts
    }

    /// Start `stage`'s agent of feature `slug`, which waited for the code
    /// graph. One of a project stopped meanwhile goes on waiting until the
    /// project is open again (`graph_waits_tick`): its tab would start the
    /// project's session anew.
    fn start_after_graph(&mut self, project: &str, slug: &str, stage: Stage) {
        let here = (self.feature(project, slug).and_then(|f| f.runs.get(&stage)))
            .is_some_and(|r| r.machine.is_none());
        if here && !self.session_runs(project) {
            return;
        }
        if self.end_graph_wait(project, slug, stage) && self.starts_while_paused() {
            self.open_held_agent(project, slug, stage, true);
        }
    }

    /// The agents of `project` waiting for a code graph: past `START_WAIT`
    /// one starts without it, and one whose build a restart cut off has it
    /// built again.
    pub(crate) fn graph_waits_tick(&mut self, project: &str) {
        let now = crate::feature::now();
        let waits: Vec<(String, Stage, bool, String)> = (self.view.features.all.get(project))
            .into_iter()
            .flatten()
            .filter(|f| f.writer.is_none())
            .flat_map(|f| f.runs.iter().map(move |(stage, r)| (f, *stage, r)))
            .filter_map(|(f, stage, r)| {
                let late = now.saturating_sub(r.awaits_graph()?) >= START_WAIT;
                let text = format!(
                    "The code graph of \u{201c}{}\u{201d} isn't ready after {} minutes: {} starts on {} without it",
                    f.title,
                    START_WAIT / 60,
                    r.agent,
                    stage.label()
                );
                Some((f.slug.clone(), stage, late, text))
            })
            .collect();
        for (slug, stage, late, text) in waits {
            let building = self.ensure_feature_graphs(project, &slug);
            if late {
                tracing::warn!("{project}/{slug}: {text}");
                self.show_warning(text);
            }
            if late || !building {
                self.start_after_graph(project, &slug, stage);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        feature::{
            agents::StageRun,
            run::{Phase, Starting},
        },
        flow::engine::{Engine, Fake, tests as engines},
    };

    const AT: Stage = Stage::Discover;

    /// An engine whose feature `p/a` holds Discover's prompt, with no tab.
    /// Its project keeps a graph, and its session runs. No thread runs: a
    /// test says what a build came to.
    fn held(name: &str) -> (Engine, Fake) {
        let root = engines::root(name);
        std::fs::create_dir_all(root.join(graph::OUT_DIR)).unwrap();
        std::fs::write(graph::file(&root), "{}").unwrap();
        let (mut engine, fake) = engines::engine(&root);
        let repo = crate::features::fixtures::repo("api", true);
        let mut f = crate::features::fixtures::feature("a", vec![repo], 0);
        f.project = "p".into();
        f.root = root.clone();
        let run = StageRun {
            n: 1,
            agent: "Qwen Code".into(),
            base: "qwen".into(),
            prompt: root.join("discover-1.md"),
            phase: Phase::Prompt,
            ..StageRun::default()
        };
        f.runs.insert(AT, run);
        engine.view.features.all.insert("p".into(), vec![f]);
        engine.view.cli_agents = vec![crate::agents::cli::CliAgent {
            name: "Qwen Code".into(),
            command: "qwen".into(),
            icon: crate::agents::icons::AgentIcon::Qwen,
        }];
        (fake.sessions.lock().unwrap()).insert("gerdr-p".into(), Default::default());
        (engine, fake)
    }

    fn run(engine: &Engine) -> &StageRun {
        &engine.feature("p", "a").unwrap().runs[&AT]
    }

    fn waits(engine: &Engine) -> bool {
        run(engine).awaits_graph().is_some()
    }

    fn opened(fake: &Fake) -> usize {
        fake.opened.lock().unwrap().len()
    }

    /// A build of the feature's graphs as it is now came to `built`.
    fn ends(engine: &mut Engine, built: graph::Built) {
        let folders = graph::folders(engine.feature("p", "a").unwrap());
        engine.feature_graphs_built(("p", "a"), "A", &folders, built);
    }

    #[test]
    fn a_new_agent_waits_for_the_graph_and_starts_whatever_came_of_it() {
        let failed = graph::Built {
            failed: Some("exited with 3".into()),
            ..Default::default()
        };
        let missing = graph::Built {
            missing: true,
            ..Default::default()
        };
        for (i, built) in [graph::Built::default(), failed, missing]
            .into_iter()
            .enumerate()
        {
            let (mut engine, fake) = held(&format!("graph-wait-{i}"));
            engine.open_held_agent("p", "a", AT, false);
            assert!(waits(&engine));
            assert_eq!(opened(&fake), 0);
            ends(&mut engine, built);
            assert!(!waits(&engine));
            assert_eq!(opened(&fake), 1);
            let run = run(&engine);
            assert!(run.pane.is_some() && !run.unsent());
            // Nobody waits any more: another build starts none.
            ends(&mut engine, graph::Built::default());
            assert_eq!(opened(&fake), 1);
        }
    }

    #[test]
    fn a_project_without_a_graph_or_a_session_starts_its_agent_at_once() {
        let (mut engine, fake) = held("graph-none");
        let root = engine.feature("p", "a").unwrap().root.clone();
        std::fs::remove_file(graph::file(&root)).unwrap();
        engine.open_held_agent("p", "a", AT, false);
        assert_eq!((waits(&engine), opened(&fake)), (false, 1));
        let (mut engine, fake) = held("graph-no-session");
        fake.sessions.lock().unwrap().clear();
        engine.open_held_agent("p", "a", AT, false);
        assert_eq!((waits(&engine), opened(&fake)), (false, 1));
    }

    #[test]
    fn a_first_start_waits_and_a_refused_one_asks_for_no_graph() {
        let (mut engine, fake) = held("graph-first");
        let root = engine.feature("p", "a").unwrap().root.clone();
        store::TEST_ROOT.with_borrow_mut(|r| *r = Some(root.clone()));
        engine.feature_mut("p", "a").unwrap().runs.clear();
        let agents = std::mem::take(&mut engine.view.cli_agents);
        engine.start_stage_agent_now("p", "a", AT, false);
        assert!(engine.feature("p", "a").unwrap().runs.is_empty());
        assert!(
            engine.jobs.graphs.is_empty(),
            "refused: graphify doesn't run"
        );
        engine.view.cli_agents = agents;
        engine.start_stage_agent_now("p", "a", AT, false);
        assert_eq!((waits(&engine), opened(&fake)), (true, 0));
        assert!(!engine.jobs.graphs.is_empty());
        // Pressed again it only says so.
        engine.start_stage_agent_now("p", "a", AT, false);
        assert_eq!(run(&engine).n, 1);
        ends(&mut engine, graph::Built::default());
        store::TEST_ROOT.with_borrow_mut(|r| *r = None);
        assert_eq!((waits(&engine), opened(&fake)), (false, 1));
        assert_eq!(run(&engine).n, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_taken_down_starts_no_agent() {
        let (mut engine, fake) = held("graph-stopped");
        engine.open_held_agent("p", "a", AT, false);
        let stopped = graph::Built {
            stopped: true,
            ..Default::default()
        };
        ends(&mut engine, stopped);
        assert_eq!((waits(&engine), opened(&fake)), (false, 0));
        assert!(run(&engine).unsent(), "Start agent still has its prompt");
    }

    #[test]
    fn repositories_changed_during_a_build_are_built_before_the_agent_starts() {
        let (mut engine, fake) = held("graph-repos");
        engine.open_held_agent("p", "a", AT, false);
        engine.feature_graphs_built(("p", "a"), "A", &[], graph::Built::default());
        assert_eq!((waits(&engine), opened(&fake)), (true, 0));
        ends(&mut engine, graph::Built::default());
        assert_eq!((waits(&engine), opened(&fake)), (false, 1));
    }

    #[test]
    fn a_stopped_projects_agent_waits_until_it_is_open_again() {
        let (mut engine, fake) = held("graph-project");
        engine.open_held_agent("p", "a", AT, false);
        fake.sessions.lock().unwrap().clear();
        ends(&mut engine, graph::Built::default());
        assert_eq!((waits(&engine), opened(&fake)), (true, 0));
        (fake.sessions.lock().unwrap()).insert("gerdr-p".into(), Default::default());
        // The build is asked for again, as after a restart.
        engine.graph_waits_tick("p");
        assert_eq!((waits(&engine), opened(&fake)), (true, 0));
        ends(&mut engine, graph::Built::default());
        assert_eq!((waits(&engine), opened(&fake)), (false, 1));
    }

    #[test]
    fn past_the_wait_an_agent_starts_without_the_graph_and_says_so() {
        let (mut engine, fake) = held("graph-late");
        engine.open_held_agent("p", "a", AT, false);
        let since = crate::feature::now() - START_WAIT;
        let f = engine.feature_mut("p", "a").unwrap();
        f.runs.get_mut(&AT).unwrap().starting = Some(Starting::for_graph(since));
        engine.out.clear();
        engine.graph_waits_tick("p");
        assert_eq!((waits(&engine), opened(&fake)), (false, 1));
        let said: Vec<String> = (engine.out.iter())
            .filter_map(|e| Some(e.words()?.text))
            .collect();
        assert!(
            said.iter()
                .any(|t| t.contains("isn't ready after 2 minutes")),
            "{said:?}"
        );
    }

    #[test]
    fn the_toast_names_one_exclude_file_and_counts_many() {
        assert_eq!(excluded_text(&[]), None);
        let one = excluded_text(&["/r/.git/info/exclude".into()]).unwrap();
        assert_eq!(one, "Added /graphify-out/ to /r/.git/info/exclude");
        let many = excluded_text(&vec!["/r/x".into(); 40]).unwrap();
        assert_eq!(
            many,
            "Added /graphify-out/ to the git exclude files of 40 repositories"
        );
    }

    #[test]
    fn the_toast_names_one_linked_file_and_counts_many() {
        assert_eq!(linked_text(&[]), None);
        let one = linked_text(&["/r/.graphifyignore".into()]).unwrap();
        assert_eq!(
            one,
            "Linked /r/.graphifyignore to the project's copy, kept out of git"
        );
        let many = linked_text(&vec!["/r/x".into(); 3]).unwrap();
        assert_eq!(
            many,
            "Linked 3 .graphifyignore files to the project's copies, kept out of git"
        );
    }
}
