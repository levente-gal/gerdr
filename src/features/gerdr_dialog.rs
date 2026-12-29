//! `Gerdr`'s side of the new feature dialog and of a feature's repositories.

#[cfg(feature = "desktop")]
mod desktop;

use crate::flow::Done;
use super::*;

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct NewFeaturePopup;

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
        self.ensure_feature_graphs(project, slug);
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
/// it was started from (`Engine::create_feature`).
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
            fresh_fixes: true,
            setup: None,
            setup_waits: Default::default(),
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
    fn link_feature(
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
