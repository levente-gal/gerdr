//! What a gerdr with a window adds to `project_run`.

use super::*;
use crate::feature::proposals;

impl Gerdr {
    /// The Features menu's rows of the project runs: there only for a
    /// project of a team; a kind's Review once its last one has proposals,
    /// Open once they were filed or made a feature.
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
            // Filed or made a feature too: its tab closed, the way back.
            if let Some(run) = latest(project, kind).filter(|run| path(run.id).is_file()) {
                items.push(MenuItem::new(
                    kind.review_label(run.done()),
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
    pub(in crate::features) fn run_ready(&mut self, result: Result<Run, String>) {
        match result {
            Ok(run) => self.start_run_agent(run, None),
            Err(why) => self.show_warning(why),
        }
    }

    /// Start an agent for `run` on the project's AI review agent CLI, in a
    /// tab of the project's workspace on its home, else its first;
    /// `sent`: the comments its proposals were sent back with.
    pub(in crate::features) fn start_run_agent(&mut self, mut run: Run, sent: Option<PathBuf>) {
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
        let home = self.view.skills_home();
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
    /// tab to review, one already open in any workspace as it stands. What
    /// its agent changed in the home is looked at again first.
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
        // One tab per run, in whichever workspace it was opened.
        let open = (0..self.workspaces.len()).find_map(|w| Some((w, self.doc_tab_in(w, file)?)));
        self.close_panels_for_tab();
        let (w, t) = open.unwrap_or_else(|| {
            let w = self.active_workspace;
            let doc = crate::features::stages::doc_review::proposal_doc(&run, &text);
            let mode = crate::features::doc_tab::DocMode::default_for(file);
            (w, self.insert_doc_tab(w, doc, text, mode))
        });
        self.switch_workspace(w);
        self.switch_tab(t);
        self.refresh_pointer_focus();
    }

    /// Run `id`'s proposals, or `None`, said why.
    fn run_proposals(&mut self, id: u64) -> Option<(Run, Vec<Proposal>)> {
        let Some(run) = load(id) else {
            self.show_warning("That run is gone".into());
            return None;
        };
        let found = self.proposals_read(&run.origin(), &path(id))?;
        Some((run, found))
    }

    /// Make one of run `id`'s proposals a feature: picked from a menu when
    /// it has more than one.
    pub(crate) fn run_feature(&mut self, id: u64) {
        let Some((run, found)) = self.run_proposals(id) else {
            return;
        };
        let filing = run.filing();
        if filing.locked() {
            return self.show_warning(MADE.into());
        }
        let found = filing.open(found);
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
        let anchor = crate::geometry::Rectangle::new(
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
        let Some((run, found)) = self.run_proposals(id) else {
            return;
        };
        if run.filing().locked() {
            return self.show_warning(MADE.into());
        }
        let Some(one) = found.get(n).filter(|_| !run.features_made.contains_key(&n)) else {
            return self.show_warning("That proposal is gone or a feature already".into());
        };
        let from = format!("the {}", run.what().to_lowercase());
        let seed = Seed {
            from: from.clone(),
            idea: String::new(),
            issue: None,
            brief: Some(proposals::brief(std::slice::from_ref(one), &from)),
            run: Some((id, n)),
        };
        self.open_seeded(Some(run.home.clone()), &one.title, seed);
    }

    /// A feature was made from proposal `n` of run `id`, as `slug`: the
    /// run is done once none is left.
    pub(in crate::features) fn run_made(&mut self, id: u64, n: usize, slug: &str) {
        let Some(mut run) = load(id) else {
            return;
        };
        // Proposals it can't read now stay open: Approve says why.
        let found =
            (std::fs::read_to_string(path(id)).ok()).and_then(|text| proposals::parse(&text).ok());
        let mut filing = run.filing();
        filing.made_one(n, slug, found);
        run.keep_filing(&filing);
        if let Err(why) = save(&run) {
            self.show_error(why);
        }
        if run.done() {
            self.doc_done(&run.project, "", DocFile::Proposal(id));
        }
    }
}
