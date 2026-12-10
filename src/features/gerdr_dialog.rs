//! `Gerdr`'s side of the new feature dialog and of a feature's repositories.

use super::*;

impl Gerdr {
    // ----------------------------------------------------------- dialog

    /// Open the new feature dialog for the active project, offering all
    /// its repositories: the one workspace `at` is in, else the active
    /// one's, starts ticked.
    pub fn open_new_feature(&mut self, at: Option<usize>) {
        let from = self.dialog_from(at);
        self.open_dialog(from, None);
    }

    /// Open the new feature dialog to pick pull requests to review, one per
    /// repository, from the folder of workspace `at` as `open_new_feature`.
    pub fn open_review_pulls(&mut self, at: Option<usize>) {
        let from = self.dialog_from(at);
        self.open_dialog(from, Some((String::new(), String::new(), 0)));
    }

    /// Open the review dialog on the pull requests review `slug` holds, to
    /// add or leave out some (see `change_pulls`).
    pub(crate) fn open_review_edit(&mut self, project: &str, slug: &str) {
        let Some(f) = self.feature(project, slug).cloned() else {
            return;
        };
        if let Some(why) = self.review_refusal(&f) {
            return self.show_warning(why);
        }
        if self.project.as_deref() != Some(project) {
            return;
        }
        self.open_dialog(
            Some(f.root.clone()),
            Some((String::new(), String::new(), 0)),
        );
        let Some(dialog) = self.ui.overlays.new_feature.as_mut() else {
            return;
        };
        dialog.edit(&f);
        self.find_others();
    }

    /// The folder the dialog opens from: workspace `at`'s, else the active
    /// one's, else the project's first workspace's.
    pub(crate) fn dialog_from(&self, at: Option<usize>) -> Option<PathBuf> {
        let project = self.projects.project(self.project.as_deref()?)?;
        at.and_then(|i| self.workspaces.get(i))
            .or_else(|| self.workspace())
            .map(|ws| ws.dir.clone())
            .or_else(|| project.workspaces.first().map(|w| w.dir.clone()))
    }

    /// Open the new feature dialog from folder `from`; with `wanted`, to
    /// review pull requests, that one (host, slug, number) picked once
    /// listed (number 0: none).
    pub(crate) fn open_dialog(
        &mut self,
        from: Option<PathBuf>,
        wanted: Option<(String, String, u64)>,
    ) {
        let what = match wanted {
            Some(_) => "review pull requests",
            None => "start a feature",
        };
        let Some(id) = self.project.clone() else {
            return self.show_warning(format!("Open a project to {what} in"));
        };
        let Some(from) = from else {
            return self.show_warning(format!("Add a workspace with a folder to {what}"));
        };
        self.ui.overlays.dialog_serial += 1;
        let serial = self.ui.overlays.dialog_serial;
        self.ui.overlays.context_menu = None;
        self.stop_key_repeat();
        let mut dialog = NewFeatureDialog::new(id.clone(), serial, from.clone());
        let workflow = self.projects.project(&id).map(|p| &p.workflow);
        dialog.review = wanted.map(|w| {
            let (reviewers, default_reviewer) = crate::features::stages::agents::new_review_chips(
                workflow,
                &self.launcher.cli_agents,
            );
            Reviewing {
                wanted: (w.2 != 0).then_some(w),
                reviewers,
                default_reviewer,
                ..Reviewing::default()
            }
        });
        self.ui.overlays.new_feature = Some(dialog);
        self.find_home_root(&id, from, serial);
        // It takes the pointer from the client under it.
        self.refresh_pointer_focus();
    }

    /// Open the new feature dialog from folder `from` seeded with `seed`:
    /// its title written, what it came from said, its idea kept for
    /// Discover once created.
    pub(crate) fn open_seeded(&mut self, from: Option<PathBuf>, title: &str, seed: Seed) {
        self.open_dialog(from, None);
        if let Some(dialog) = self.ui.overlays.new_feature.as_mut() {
            dialog.title.set(title);
            dialog.seed = Some(seed);
        }
    }

    /// Find project `id`'s root from folder `from` off the thread, for the
    /// dialog of `serial`.
    fn find_home_root(&mut self, id: &str, from: PathBuf, serial: u64) {
        let Some(project) = self.projects.project(id) else {
            return;
        };
        let (workspace_dirs, ignore, bases) = root_search(project);
        let others = self.projects.other_projects_dirs(id);
        self.feature_work(None, move |_| Done::Found {
            serial,
            from: layout::main_top(&from),
            result: layout::find_project_root(&from, &workspace_dirs, &others, &ignore, &bases),
        });
    }

    /// Read off the thread (checklist D3) which repositories the feature
    /// panel can offer: those of its project, and of the projects it links
    /// for what it holds or held of them. What was found before stays until
    /// the new read is in. A linked project with no workspace folder has
    /// none to find. A shipped feature's
    /// repositories can't change: it looks nowhere.
    pub(crate) fn find_repo_sources(&mut self) {
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_ref() else {
            return;
        };
        let (project, slug) = (panel.project.clone(), panel.slug.clone());
        let Some(feature) = self.feature(&project, &slug).filter(|f| linkable(f)) else {
            return;
        };
        let home_dir = feature.dir.clone();
        let known = |source: &Option<String>| {
            (panel.sources.iter())
                .find(|s| s.project == *source)
                .map_or(Finding::Looking, |s| s.finding.clone())
        };
        let mut sources = Vec::new();
        let mut finds = Vec::new();
        // The home project first, whatever its place in the store.
        let (home, others): (Vec<_>, Vec<_>) = (self.projects.projects.iter())
            .filter(|p| p.id == project || feature.link(&p.id).is_some())
            .partition(|p| p.id == project);
        for p in home.into_iter().chain(others) {
            let is_home = p.id == project;
            let search = root_search(p);
            let from = match is_home {
                true => Some(home_dir.clone()),
                false => search.0.first().cloned(),
            };
            let Some(from) = from else { continue };
            let source = (!is_home).then(|| p.id.clone());
            sources.push(RepoSource {
                finding: known(&source),
                project: source.clone(),
                name: p.name.clone(),
            });
            finds.push((
                source,
                from,
                search,
                self.projects.other_projects_dirs(&p.id),
            ));
        }
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.found_sources(sources);
        }
        for (source, from, (dirs, ignore, bases), others) in finds {
            let (project, slug) = (project.clone(), slug.clone());
            self.feature_work(None, move |_| Done::FoundRepos {
                project,
                slug,
                source,
                result: layout::find_project_root(&from, &dirs, &others, &ignore, &bases),
            });
        }
    }

    /// Make feature `slug` hold repository `key` on its branch: a new
    /// worktree from its base. Taken
    /// out before, it gets a new branch.
    pub(super) fn add_repo_to_feature(&mut self, project: &str, slug: &str, key: &str) {
        let busy = self.view.feature_busy(project, slug);
        if self
            .view
            .features
            .repos_locked(&mut ui!(self), busy, project, slug)
        {
            return;
        }
        let Some((source, found)) = self.ui.overlays.feature_tab.offered_repo(key) else {
            return self.show_warning(format!(
                "{key} wasn't found among the projects' repositories"
            ));
        };
        let Finding::Found(root) = source.finding else {
            return;
        };
        let add = AddSpec {
            project: source.project,
            name: source.name,
            root,
            names: vec![found.name],
        };
        let act = crate::flow::Act::LinkRepos { adds: vec![add] };
        self.flow_act::<()>(project, slug, act);
    }

    /// Let agents of feature `slug` read repository `key`'s main checkout:
    /// no git, no worktree. An agent running keeps what it started with,
    /// which the toast says.
    pub(super) fn add_context_repo(&mut self, project: &str, slug: &str, key: &str) {
        let busy = self.view.feature_busy(project, slug);
        if self
            .view
            .features
            .repos_locked(&mut ui!(self), busy, project, slug)
        {
            return;
        }
        let Some((source, found)) = self.ui.overlays.feature_tab.offered_repo(key) else {
            return self.show_warning(format!(
                "{key} wasn't found among the projects' repositories"
            ));
        };
        let repo = feature::ContextRepo {
            name: found.name,
            main: found.main,
            project: source.project,
        };
        let act = crate::flow::Act::AddContext { repo };
        if !self.flow_act::<bool>(project, slug, act) {
            return;
        }
        self.ui
            .overlays
            .feature_tab
            .select_repo(&self.view.features, project, slug, key);
        self.show_success(context_text(&self.repo_name(project, slug, key)));
    }

    /// Stop offering repository `key` to agents of feature `slug`: nothing
    /// is lost, and the toast can undo it (checklist C4).
    pub(super) fn drop_context_repo(&mut self, project: &str, slug: &str, key: &str) {
        let busy = self.view.feature_busy(project, slug);
        if self
            .view
            .features
            .repos_locked(&mut ui!(self), busy, project, slug)
        {
            return;
        }
        let named = self.repo_name(project, slug, key);
        let act = crate::flow::Act::DropContext {
            key: key.to_owned(),
        };
        let Some(repo) = self.flow_act::<Option<feature::ContextRepo>>(project, slug, act) else {
            return;
        };
        let title = self
            .feature(project, slug)
            .map(|f| f.title.clone())
            .unwrap_or_default();
        self.ui
            .overlays
            .feature_tab
            .select_repo(&self.view.features, project, slug, key);
        let undo = MenuAction::RestoreContextRepo {
            project: project.to_owned(),
            slug: slug.to_owned(),
            repo: Box::new(repo),
        };
        self.toast_with(
            format!("\u{201c}{title}\u{201d} no longer has {named} as context"),
            Level::Success,
            Some(("Undo".to_owned(), undo)),
        );
    }

    /// Undo `drop_context_repo`.
    pub(crate) fn restore_context_repo(
        &mut self,
        project: &str,
        slug: &str,
        repo: feature::ContextRepo,
    ) {
        let key = repo.key();
        if !self.flow_act::<bool>(project, slug, crate::flow::Act::RestoreContext { repo }) {
            return;
        }
        self.ui
            .overlays
            .feature_tab
            .select_repo(&self.view.features, project, slug, &key);
    }

    /// List the store's other projects in the dialog's picker, once, and
    /// find each one's root off the thread (checklist D3), as the home
    /// one's is: from its first workspace's folder.
    fn find_others(&mut self) {
        let Some(dialog) = self.ui.overlays.new_feature.as_ref() else {
            return;
        };
        if (!dialog.picking && dialog.link_first.is_empty()) || !dialog.others.is_empty() {
            return;
        }
        let (home, serial) = (dialog.project.clone(), dialog.serial);
        let mut others = Vec::new();
        let mut finds = Vec::new();
        for p in self.projects.projects.iter().filter(|p| p.id != home) {
            let (dirs, ignore, bases) = root_search(p);
            let root = match dirs.first() {
                Some(from) => {
                    let theirs = self.projects.other_projects_dirs(&p.id);
                    finds.push((
                        p.id.clone(),
                        from.clone(),
                        dirs.clone(),
                        theirs,
                        ignore,
                        bases,
                    ));
                    Finding::Looking
                }
                None => Finding::Failed("it has no workspace with a folder".into()),
            };
            others.push(Other {
                project: p.id.clone(),
                name: p.name.clone(),
                root,
                linked: dialog.link_first.contains(&p.id),
                touched: Vec::new(),
            });
        }
        if let Some(dialog) = self.ui.overlays.new_feature.as_mut() {
            dialog.others = others;
            dialog.link_first.clear();
        }
        for (project, from, dirs, theirs, ignore, bases) in finds {
            self.feature_work(None, move |_| Done::FoundOther {
                serial,
                project,
                result: layout::find_project_root(&from, &dirs, &theirs, &ignore, &bases),
            });
        }
    }

    /// Read off the thread (checklist D3) the branches of the dialog's
    /// repositories not looked at yet, then what origin says their default
    /// is: a clone's `origin/HEAD` can be long out of date. A base the
    /// project's settings set isn't asked about. Takes as long as the
    /// network does, so the branches come first, and the row says which it
    /// has meanwhile.
    pub(super) fn find_bases(&mut self) {
        let Some(dialog) = self.ui.overlays.new_feature.as_mut() else {
            return;
        };
        if dialog.review.is_some() {
            return self.find_pulls();
        }
        let (home, serial) = (dialog.project.clone(), dialog.serial);
        for (repo, found) in dialog.unlooked() {
            let of = repo.0.as_deref().unwrap_or(&home);
            let set =
                (self.projects.project(of)).is_some_and(|p| p.workflow.base.contains_key(&repo.1));
            self.feature_work(None, move |tx| {
                let result = layout::branches_of(&found.main);
                let branches = Done::BaseBranches {
                    serial,
                    repo: repo.clone(),
                    result,
                };
                if set {
                    return branches;
                }
                // It fails only once the loop is gone, as in `feature_work`.
                let _ = tx.send(branches);
                Done::RemoteBase {
                    serial,
                    repo,
                    result: crate::git::runner::remote_default(&found.main),
                }
            });
        }
    }

    /// List off the thread (checklist D3) the open pull requests of the
    /// review dialog's repositories not listed yet.
    fn find_pulls(&mut self) {
        let Some(dialog) = self.ui.overlays.new_feature.as_mut() else {
            return;
        };
        let serial = dialog.serial;
        let wanted = dialog.review.as_ref().and_then(|r| r.wanted.clone());
        for (repo, main) in dialog.unlisted() {
            let wanted = wanted.clone();
            self.feature_work(None, move |_| Done::OpenPulls {
                serial,
                result: feature::pr::open_pulls(&main, wanted.as_ref()),
                repo,
            });
        }
    }

    /// How many repositories the dialog shows at once (laid out: keys and
    /// the wheel decide the next frame's rows with it).
    fn new_feature_fit(&self) -> usize {
        let Some(dialog) = &self.ui.overlays.new_feature else {
            return 1;
        };
        dialog.layout(self.output_size()).rows.len()
    }

    /// A key while the new feature dialog has the keyboard.
    pub fn new_feature_key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<DialogOutcome> {
        let fit = self.new_feature_fit();
        let outcome = self
            .ui
            .overlays
            .new_feature
            .as_mut()?
            .key(mods, sym, typed, fit);
        self.find_others();
        self.find_bases();
        outcome
    }

    /// Do what the new feature dialog asked: create the feature off the
    /// thread, shown in the tasks panel meanwhile.
    pub fn apply_new_feature(&mut self, outcome: DialogOutcome) {
        let Some(dialog) = self.ui.overlays.new_feature.take() else {
            return;
        };
        // Gone, what is under the pointer gets it back.
        self.refresh_pointer_focus();
        let (title, root, touched, links) = match outcome {
            // An issue's start ends with its dialog: the issue goes back.
            DialogOutcome::Cancel => {
                if let Some(slug) = dialog.starting {
                    let act = crate::flow::Act::Starting {
                        act: starting::Act::Stop,
                    };
                    self.flow_act::<()>(&dialog.project, &slug, act);
                }
                return;
            }
            DialogOutcome::Create {
                title,
                root,
                touched,
                links,
            } => (title, root, touched, links),
            DialogOutcome::Review {
                title,
                root,
                links,
                picks,
                into: Some(slug),
                ..
            } => {
                let root = Box::new(root);
                let act = crate::flow::Act::AddPulls {
                    root,
                    links,
                    picks,
                    title,
                };
                self.flow_act::<()>(&dialog.project, &slug, act);
                return;
            }
            DialogOutcome::Review {
                title,
                root,
                links,
                picks,
                into: None,
                reviewer,
            } => {
                let project = dialog.project;
                let root = Box::new(root);
                let act = crate::flow::Act::StartReview {
                    root,
                    links,
                    picks,
                    title,
                    reviewer,
                };
                self.flow_act::<()>(&project, "", act);
                return;
            }
        };
        let project = dialog.project;
        let then = match dialog.seed {
            Some(seed) => starting::Then::Seeded(seed),
            None => starting::Then::Plain,
        };
        let act = crate::flow::Act::MakeFeature {
            title,
            then,
            focus: true,
            work: Box::new(starting::Work::Dialog {
                root,
                touched,
                links,
            }),
            was: dialog.starting,
        };
        self.flow_act::<Option<String>>(&project, "", act);
    }

    /// A left click while the new feature dialog is open.
    pub fn new_feature_click(&mut self, pos: Point<f64, Logical>) {
        let Some(layout) = self.new_feature_drawn().cloned() else {
            return;
        };
        let Some(dialog) = self.ui.overlays.new_feature.as_mut() else {
            return;
        };
        let (outcome, picked) = dialog.click(dialog.hit(&layout, pos));
        if picked {
            self.find_others();
        }
        self.find_bases();
        if let Some(outcome) = outcome {
            self.apply_new_feature(outcome);
        }
    }

    /// The pointer moved while the new feature dialog is open: a reviewer
    /// chip offers its agent's name.
    pub fn new_feature_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let layout = self.new_feature_drawn()?.clone();
        let dialog = self.ui.overlays.new_feature.as_mut()?;
        dialog.hover = dialog.hit(&layout, pos);
        let (Some(NewFeatureHit::Reviewer(i)), None) = (dialog.hover, &dialog.choosing) else {
            return None;
        };
        let chip = dialog.reviewers().get(i)?;
        let (_, _, spots) = layout.reviewer.as_ref()?;
        Some(Tooltip::new(&chip.name, *spots.get(i)?))
    }

    /// Scroll the dialog's repositories `by` rows.
    pub fn new_feature_scroll(&mut self, by: isize) {
        let fit = self.new_feature_fit();
        if let Some(dialog) = self.ui.overlays.new_feature.as_mut() {
            let most = dialog.repos().saturating_sub(fit.max(1));
            dialog.top = dialog.top.saturating_add_signed(by).min(most);
        }
    }

    /// The new feature dialog as the last frame drew it, while it is open.
    fn new_feature_drawn(&self) -> Option<&chrome::NewFeatureLayout> {
        let drawn = self.chrome.drawn().new_feature.as_ref();
        drawn.filter(|_| self.ui.overlays.new_feature.is_some())
    }

    pub fn new_feature_view(&self) -> Option<NewFeatureView> {
        self.ui.overlays.new_feature_view(&self.projects)
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct NewFeaturePopup;

impl crate::overlay::Popup for NewFeaturePopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the new feature dialog", true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.new_feature.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.new_feature_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.new_feature_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        (g.new_feature_drawn())
            .is_some_and(|l| l.controls().iter().any(|r| r.to_f64().contains(pos)))
    }

    fn hover(&self, g: &mut Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.new_feature_hover(pos)
    }

    /// Its repositories move by whole rows.
    fn scroll(&self, g: &mut Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        let Some(motion) = motion else {
            return;
        };
        let rows = g.motion_rows(motion, chrome::new_feature_row_pitch());
        if rows != 0 {
            g.new_feature_scroll(rows);
        }
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        let outcome = g.new_feature_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| g.apply_new_feature(outcome)))
    }

    fn close(&self, g: &mut Gerdr) {
        g.apply_new_feature(DialogOutcome::Cancel);
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        let view = g.new_feature_view()?;
        Some(chrome::new_feature_field(
            &view,
            g.new_feature_drawn()?,
            g.scale(),
        ))
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        Some(g.ui.overlays.new_feature.as_mut()?.field_mut())
    }
}

impl crate::flow::engine::Engine {
    /// Bring `adds` into the folders of open feature `slug` off the thread, shown in the tasks panel meanwhile. A setup or check
    /// under way has a copy of the feature that wouldn't see them: refused
    /// meanwhile.
    pub(crate) fn link_repos(&mut self, project: String, slug: String, adds: Vec<AddSpec>) {
        let names: Vec<String> = adds.iter().flat_map(|a| a.names.iter().cloned()).collect();
        self.link_found(project, slug, &names.join(", "), move |_| Ok(adds));
    }

    /// Bring the repositories project `project`'s home holds into each open
    /// feature that has none yet (`layout::needs_repository`).
    pub(crate) fn link_new_repos(&mut self, project: &str) {
        let slugs: Vec<String> = (self.view.features.all.get(project).into_iter().flatten())
            .filter(|f| f.status == feature::Status::Open && layout::needs_repository(f))
            .map(|f| f.slug.clone())
            .collect();
        for slug in slugs {
            self.link_home_repos(project, &slug);
        }
    }

    /// Whether `stage` of feature `slug` is Build, with no repository to
    /// build in: then the user is told, and those its home holds by now
    /// are brought in.
    pub(crate) fn lacks_repository(&mut self, project: &str, slug: &str, stage: Stage) -> bool {
        let Some(feature) = (self.feature(project, slug))
            .filter(|f| stage == Stage::Build && layout::needs_repository(f))
        else {
            return false;
        };
        let title = feature.title.clone();
        if layout::none_to_link(feature) {
            self.show_warning(layout::NO_REPOSITORY.into());
        } else if self.link_home_repos(project, slug) {
            self.show_warning(format!(
                "\u{201c}{title}\u{201d} had no repository: adding the project's to it; start Build once it is done"
            ));
        }
        true
    }

    /// Bring the repositories in the home of `project` into feature `slug`.
    /// Whether it began.
    fn link_home_repos(&mut self, project: &str, slug: &str) -> bool {
        // Reads the projects again if it is time to.
        self.session(project);
        let Some(of) = self.projects.project(project) else {
            return false;
        };
        let name = of.name.clone();
        let (dirs, ignore, bases) = root_search(of);
        let others = self.projects.other_projects_dirs(project);
        let find = move |feature: &Feature| {
            let root = layout::find_project_root(&feature.root, &dirs, &others, &ignore, &bases)?;
            let names: Vec<String> = (root.repos.iter())
                .filter(|r| r.main.starts_with(&root.path))
                .map(|r| r.name.clone())
                .collect();
            if names.is_empty() {
                return Err("the project leaves out every one in its home".into());
            }
            Ok(vec![AddSpec {
                project: None,
                name,
                root,
                names,
            }])
        };
        self.link_found(
            project.to_owned(),
            slug.to_owned(),
            "the project's repositories",
            find,
        )
    }

    /// `link_repos` of `what`, as `find` finds them off the thread. Whether
    /// it began: if not, the user is told why.
    fn link_found(
        &mut self,
        project: String,
        slug: String,
        what: &str,
        find: impl FnOnce(&Feature) -> Result<Vec<AddSpec>, String> + Send + 'static,
    ) -> bool {
        let Some(feature) = self.feature(&project, &slug).cloned() else {
            self.show_warning("That feature is gone".into());
            return false;
        };
        if self.feature_busy(&project, &slug) {
            self.show_warning(format!(
                "\u{201c}{}\u{201d} is busy; try again once it is done",
                feature.title
            ));
            return false;
        }
        // A base the project's settings set isn't asked about, as in the new
        // feature dialog (see `find_bases`).
        let set: std::collections::BTreeMap<String, _> = (self.projects.projects.iter())
            .map(|p| (p.id.clone(), p.workflow.base.clone()))
            .collect();
        let busy = Busy {
            project: project.clone(),
            slug: slug.clone(),
            job: Job::Link,
            repo: None,
            what: format!("Linking {what} to \u{201c}{}\u{201d}", feature.title),
        };
        let what = what.to_owned();
        self.feature_work(Some(busy), move |_| {
            let mut names = vec![what];
            let result = find(&feature).and_then(|mut adds| {
                names = adds.iter().flat_map(|a| a.names.iter().cloned()).collect();
                for add in &mut adds {
                    let set = set.get(add.project.as_deref().unwrap_or(&project));
                    let names = &add.names;
                    (add.root.repos.iter_mut())
                        .filter(|r| names.contains(&r.name))
                        .filter(|r| !set.is_some_and(|s| s.contains_key(&r.name)))
                        .for_each(layout::follow_origin);
                }
                layout::link_more(&feature, &[], &adds)
            });
            Done::Linked {
                project,
                slug,
                names,
                result,
            }
        });
        true
    }

    /// `names` were linked to feature `slug`, or not: kept, and what joined
    /// set up.
    pub(crate) fn feature_linked(
        &mut self,
        project: &str,
        slug: &str,
        names: &[String],
        result: Result<layout::MoreLinked, String>,
    ) {
        let (made, repos) = match result {
            Ok(made) => made,
            Err(why) => {
                tracing::warn!("linking repositories to feature {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't link {}: {why}", names.join(", ")));
            }
        };
        let Some((keys, ignores)) = self.link_feature(project, slug, made, repos) else {
            return;
        };
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let (root, title) = (feature.root.clone(), feature.title.clone());
        if let Some(key) = keys.first() {
            self.out.push(crate::flow::engine::Effect::SelectRepo {
                project: project.to_owned(),
                slug: slug.to_owned(),
                key: key.clone(),
            });
        }
        self.show_success(linked_text(&title, names, &root, &ignores));
        self.probe_feature(project, slug);
        self.rebuild_feature_graphs(project, slug);
        self.start_setup_of(project, slug, Some(keys));
    }

    /// The slug a new feature of `project` titled `title` gets: one no
    /// feature has, here or one another machine has shown here.
    pub(crate) fn new_feature_slug(&self, project: &str, title: &str) -> String {
        let all = (self.view.features.all.get(project)).map_or(&[][..], Vec::as_slice);
        let shown: Vec<Feature> = (all
            .iter()
            .chain(self.view.features.viewed.get(project).into_iter().flatten()))
        .cloned()
        .collect();
        new_slug(title, &shown)
    }
}

/// What a new feature's record is made of: its worktrees as made, and what
/// it was started from (`Act::Create`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NewFeature {
    pub title: String,
    pub root: PathBuf,
    pub multi: bool,
    pub created: Created,
    pub linked: Vec<(feature::Link, Created)>,
    pub seeded: Seeded,
}

/// What a seeded dialog's feature brings along: where it came from, its
/// issue, the skills of the run that proposed it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Seeded {
    pub from: Option<String>,
    pub issue: Option<feature::IssueRef>,
    pub skills: Vec<String>,
}

impl crate::flow::engine::Engine {
    /// Keep new feature `slug`'s record, its worktrees made: false when
    /// one of that slug is there already.
    pub(crate) fn create_feature(&mut self, project: &str, slug: &str, new: NewFeature) -> bool {
        if self.feature(project, slug).is_some() {
            tracing::warn!("creating feature {project}/{slug}: it is there already");
            return false;
        }
        // A slug used before: this folder has no link yet.
        self.view.features.docs_linked.remove(&new.created.dir);
        let now = feature::now();
        let mut repos = new.created.repos;
        let mut links = Vec::new();
        for (link, made) in new.linked {
            links.push(link);
            repos.extend(made.repos);
        }
        let mut feature = Feature {
            version: feature::VERSION,
            kind: Default::default(),
            writer: None,
            slug: slug.to_owned(),
            title: new.title,
            project: project.to_owned(),
            created: now,
            root: new.root,
            dir: new.created.dir,
            multi: new.multi,
            repos,
            links,
            status: Status::Open,
            marks: BTreeMap::new(),
            run_counts: BTreeMap::new(),
            context: Vec::new(),
            removed: Vec::new(),
            history: vec![Event {
                at: now,
                what: "Created".into(),
            }],
            shipping: Default::default(),
            ship_plan: Default::default(),
            runs: Default::default(),
            own_agents: Vec::new(),
            research: Vec::new(),
            stage_agents: Default::default(),
            stage_machines: Default::default(),
            setups_elsewhere: Vec::new(),
            came_from: None,
            epoch: 0,
            stage_models: Default::default(),
            stage_efforts: Default::default(),
            effort_defaults: true,
            retro_into: None,
            retro_filed: Vec::new(),
            skills: new.seeded.skills,
            issue: new.seeded.issue,
            // A fresh agent per milestone keeps each one's context small;
            // Ctrl+Shift+B on its page turns it off.
            fresh_milestones: true,
            milestone_tokens: Vec::new(),
            fresh_fixes: false,
            setup: None,
            checks: Default::default(),
            skip_checks: Default::default(),
            verify: None,
            sandbox: None,
            sandbox_picks: Default::default(),
            review: None,
            plan_review: None,
            viewed: Default::default(),
            manual: None,
            fix_round: None,
            last_fix_round: None,
            verify_fixes: Vec::new(),
            verify_failed: Vec::new(),
            fix_asked: Default::default(),
            comment_fixes: Vec::new(),
            ran_once: Default::default(),
            fix_rounds: 0,
            past_rounds: Vec::new(),
            drafts: Vec::new(),
            carry: None,
            unverified: None,
            checks_due: false,
            back_from: None,
        };
        if let Some(from) = new.seeded.from {
            feature.log(now, format!("Started from {from}"));
        }
        (self
            .view
            .features
            .all
            .entry(project.to_owned())
            .or_default())
        .push(feature);
        self.save_feature(project, slug);
        true
    }

    /// Take in projects linked and repositories joined to feature `slug`:
    /// the keys joined and the ignore files changed.
    pub(crate) fn link_feature(
        &mut self,
        project: &str,
        slug: &str,
        made: Vec<(feature::Link, Created)>,
        repos: Vec<Repo>,
    ) -> Option<(Vec<String>, Vec<PathBuf>)> {
        let linked = self
            .feature_mut(project, slug)?
            .linked(feature::now(), made, repos);
        self.save_feature(project, slug);
        Some(linked)
    }

    /// Let agents of feature `slug` read `repo`'s main checkout.
    pub(crate) fn add_context_repo(
        &mut self,
        project: &str,
        slug: &str,
        repo: feature::ContextRepo,
    ) -> bool {
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        feature.log(feature::now(), format!("added {} as context", repo.key()));
        feature.add_context(repo);
        self.save_feature(project, slug);
        true
    }

    /// Stop offering repository `key` to agents of feature `slug`: the
    /// repository dropped, for Undo.
    pub(crate) fn drop_context_repo(
        &mut self,
        project: &str,
        slug: &str,
        key: &str,
    ) -> Option<feature::ContextRepo> {
        let repo = self
            .feature_mut(project, slug)?
            .drop_context(feature::now(), key)?;
        self.save_feature(project, slug);
        Some(repo)
    }

    /// Undo `drop_context_repo`: false when the feature holds it since.
    pub(crate) fn restore_context_repo(
        &mut self,
        project: &str,
        slug: &str,
        repo: feature::ContextRepo,
    ) -> bool {
        let Some(feature) = self.feature_mut(project, slug) else {
            return false;
        };
        if !feature.restore_context(feature::now(), repo) {
            return false;
        }
        self.save_feature(project, slug);
        true
    }
}

impl crate::projects::Store {
    /// The workspace folders of every project but `id`, whose repositories
    /// are theirs.
    pub(crate) fn other_projects_dirs(&self, id: &str) -> Vec<PathBuf> {
        (self.projects.iter())
            .filter(|p| p.id != id)
            .flat_map(|p| p.workspaces.iter().map(|w| w.dir.clone()))
            .collect()
    }
}
