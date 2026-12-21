//! The stage flow of `features::pr::review`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::flow::Done;
use crate::flow::acted;
use crate::features::pr::review::*;
use std::path::PathBuf;
use crate::{
    feature::{self, Feature, Status, layout, pr, store},
    features::{Busy, Job},
};

impl crate::flow::engine::Engine {
    /// Why review `f`'s pull requests can't change now, if they can't.
    fn review_refused(&self, f: &Feature) -> Option<String> {
        let title = &f.title;
        if f.status != Status::Open
            || f.writer.is_some()
            || f.marks.contains_key(&feature::Stage::Ship)
        {
            return Some(format!(
                "\u{201c}{title}\u{201d} can't change its pull requests now"
            ));
        }
        self.feature_busy(&f.project, &f.slug)
            .then(|| format!("\u{201c}{title}\u{201d} is busy; try again once it is done"))
    }

    /// Title review `slug` `title`, logged and saved; a desktop's workspace
    /// follows, unless the user named it.
    fn retitle_review(&mut self, project: &str, slug: &str, title: &str) {
        let change = acted::PrTitle {
            title: title.to_owned(),
        };
        let old: String = self.changed(project, slug, change);
        self.review_retitled(slug, &old, title);
    }

    fn review_retitled(&mut self, slug: &str, old: &str, title: &str) {
        self.out.push(crate::flow::engine::Effect::ReviewRetitled {
            slug: slug.to_owned(),
            old: old.to_owned(),
            title: title.to_owned(),
        });
    }

    /// Repositories `keys` of review `slug` lost their pull requests: a
    /// desktop takes them out, asking first when that would lose work.
    fn ask_drop_repos(&mut self, project: &str, slug: &str, keys: Vec<String>) {
        self.out.push(crate::flow::engine::Effect::DropRepos {
            project: project.to_owned(),
            slug: slug.to_owned(),
            keys,
        });
    }

    /// Review the pull requests `picks` of project `project` as one, off
    /// the thread: of the repositories of `root` and of the linked projects
    /// `links`, titled `title` (empty: after the first pull request), its AI
    /// review started by `reviewer` if picked.
    pub(in crate::flow) fn start_review_of(
        &mut self,
        project: String,
        root: layout::Root,
        links: Vec<layout::LinkSpec>,
        picks: Vec<Pick>,
        title: String,
        reviewer: Option<String>,
    ) -> String {
        let taken: Vec<String> = (self.view.features.all.get(&project).into_iter().flatten())
            .chain(
                self.view
                    .features
                    .viewed
                    .get(&project)
                    .into_iter()
                    .flatten(),
            )
            .map(|f| f.slug.clone())
            .collect();
        let heads: Vec<(u64, &str)> = picks
            .iter()
            .map(|p| (p.number, p.head_ref.as_str()))
            .collect();
        let feature_slug = free_slug(&pr::slug_for(&heads), &taken);
        let numbers = numbers_of(&picks);
        let busy = Busy {
            project: project.clone(),
            slug: feature_slug.clone(),
            job: Job::Create,
            repo: None,
            what: format!("Starting the review of {numbers}"),
        };
        let slug = feature_slug.clone();
        self.feature_work(Some(busy), move |_| {
            let made = make_review(&project, &root, &links, &picks, &title, &feature_slug)
                .map(|(feature, ignores)| (reviewed_by(feature, reviewer), ignores));
            Done::PrReview {
                project,
                slug: feature_slug,
                numbers,
                result: made.map(Box::new),
            }
        });
        slug
    }

    /// Change the pull requests review `slug` of project `project` holds to
    /// `picks`, of the repositories of `root` and linked projects `links`,
    /// as the review dialog has them: those new are added off the thread,
    /// then those left out go (see `check_remove_repos`), asking first when
    /// that would lose work. A `title` given titles it so.
    pub(in crate::flow) fn change_pulls(
        &mut self,
        project: String,
        slug: String,
        root: layout::Root,
        links: Vec<layout::LinkSpec>,
        picks: Vec<Pick>,
        title: String,
    ) {
        let Some(mut f) = self.feature(&project, &slug).cloned() else {
            return self.show_warning("That review is gone".into());
        };
        if let Some(why) = self.review_refused(&f) {
            return self.show_warning(why);
        }
        let title = title.trim();
        let retitled = !title.is_empty() && title != f.title;
        if retitled {
            self.retitle_review(&project, &slug, title);
            f.title = title.to_owned();
        }
        let (adds, drops) = match pull_changes(&f, &picks) {
            Ok(changes) => changes,
            Err(why) => return self.show_warning(why),
        };
        if adds.is_empty() && drops.is_empty() {
            return match retitled {
                true => self.show_success(format!("The review is \u{201c}{}\u{201d} now", f.title)),
                false => self.show_notice(format!(
                    "\u{201c}{}\u{201d} holds those pull requests already",
                    f.title
                )),
            };
        }
        if adds.is_empty() {
            return self.ask_drop_repos(&project, &slug, drops);
        }
        let numbers = numbers_of(&adds);
        let busy = Busy {
            project: project.clone(),
            slug: slug.clone(),
            job: Job::Link,
            repo: None,
            what: format!("Adding {numbers} to \u{201c}{}\u{201d}", f.title),
        };
        self.feature_work(Some(busy), move |_| {
            let added = add_pulls(&f, &root, &links, &adds);
            Done::ReviewAdded {
                project,
                slug,
                drops,
                result: added.map(Box::new),
            }
        });
    }

    /// Pull requests were added to review `slug`, or not: kept, its brief
    /// told of them, those of the user's set up; then `drops` go.
    pub(in crate::flow) fn review_added(
        &mut self,
        project: &str,
        slug: &str,
        drops: Vec<String>,
        result: Result<Box<Added>, String>,
    ) {
        let ((made, repos), all) = match result {
            Ok(added) => *added,
            Err(why) => {
                tracing::warn!("adding pull requests to {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't add the pull requests: {why}"));
            }
        };
        let pulls = all.iter().map(|d| d.pull.clone()).collect();
        let change = acted::PrAdded { made, repos, pulls };
        let (old, title): (String, String) = self.changed(project, slug, change);
        self.review_retitled(slug, &old, &title);
        // Not kept: the daemon's refusal said why.
        if title.is_empty() {
            return;
        }
        let data = store::dir(None, project, slug);
        let brief = feature::artifacts::path(&data, feature::Stage::Discover)
            .unwrap_or_else(|| data.join("brief.md"));
        // One left out and picked again is in it already.
        let had = std::fs::read_to_string(&brief).unwrap_or_default();
        let new: Vec<pr::Details> = (all.iter())
            .filter(|d| !had.contains(&format!("]({})", d.pull.url)))
            .cloned()
            .collect();
        if !new.is_empty() {
            let more = format!("\n{}", pr::briefs(&new));
            let appended = std::fs::OpenOptions::new()
                .append(true)
                .open(&brief)
                .and_then(|mut file| std::io::Write::write_all(&mut file, more.as_bytes()));
            if let Err(err) = appended {
                tracing::warn!("adding to the brief {}: {err}", brief.display());
            }
        }
        let numbers: Vec<String> = all.iter().map(|d| format!("#{}", d.pull.number)).collect();
        self.show_success(format!(
            "\u{201c}{title}\u{201d} reviews {} too",
            numbers.join(", ")
        ));
        self.probe_feature(project, slug);
        self.rebuild_feature_graphs(project, slug);
        // Someone else's code runs only when asked, as when it was made.
        let ours: Vec<String> = (all.iter())
            .filter(|d| d.pull.works_here())
            .map(|d| d.pull.repo.clone())
            .collect();
        if !ours.is_empty() {
            self.start_setup_of(project, slug, Some(ours));
        }
        if !drops.is_empty() {
            self.ask_drop_repos(project, slug, drops);
        }
    }

    /// The review of pull requests `numbers` (`#12, #14`) was made as
    /// `slug`, or not: keep it, show it and set it up.
    pub(in crate::flow) fn pr_review_made(
        &mut self,
        project: String,
        slug: String,
        numbers: String,
        result: Result<Box<(Feature, Vec<PathBuf>)>, String>,
    ) {
        let (feature, ignores) = match result {
            Ok(made) => *made,
            Err(why) => {
                tracing::warn!("starting the review of {numbers} in {project}: {why}");
                return self.show_error(format!("Couldn't start the review of {numbers}: {why}"));
            }
        };
        let text = crate::features::created_text(&feature.title, &feature.root, &ignores);
        self.view.features.docs_linked.remove(&feature.dir);
        if !self.create_review(&project, feature) {
            return;
        }
        self.out.push(crate::flow::engine::Effect::OpenReview {
            project: project.clone(),
            slug: slug.clone(),
        });
        // Someone else's code runs only when asked: a setup runs its install
        // scripts, as its checks run its tests.
        let theirs = self
            .feature(&project, &slug)
            .is_some_and(Feature::posts_review);
        match theirs {
            true => self.show_success(
                format!("{text} \u{b7} not set up: that would run the code of {numbers}; set it up (Ctrl+Shift+U) once you trust it"),
            ),
            false => {
                self.show_success(text);
                self.start_setup_of(&project, &slug, None);
            }
        }
        self.refresh_feature_graphs(&project, &slug, true);
    }
}
