//! `Gerdr`'s side of taking repositories out, shipping and removing a feature.

#[cfg(feature = "desktop")]
mod desktop;

use super::*;
use crate::features::shipping::change::ShipChange;

impl crate::flow::engine::Engine {
    /// Take repositories `keys` out of feature `slug` off the thread, as
    /// `how` says: their worktrees and branches go.
    pub(crate) fn remove_repos_now(
        &mut self,
        project: &str,
        slug: &str,
        keys: Vec<String>,
        how: RepoRemoval,
    ) {
        let RepoRemoval { force, to_context } = how;
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} is busy; try again once it is done",
                feature.title
            ));
        }
        let names = self.projects.names(&feature);
        let named: Vec<String> = (keys.iter())
            .map(|k| {
                feature
                    .repo(k)
                    .map_or_else(|| k.clone(), |r| names.label(r))
            })
            .collect();
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::RemoveRepos,
            repo: None,
            what: format!(
                "Removing {} from \u{201c}{}\u{201d}",
                named.join(", "),
                feature.title
            ),
        };
        let graphs = (self.jobs.graphs)
            .get(&(project.to_owned(), slug.to_owned()))
            .cloned();
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| {
            stop_graphs(graphs);
            Done::ReposRemoved {
                results: layout::remove_repos(&feature, &keys, force),
                project,
                slug,
                to_context,
            }
        });
    }

    /// Repositories were taken out of feature `slug`, or not: those gone
    /// leave it, with a link left with none, kept.
    pub(crate) fn feature_repos_removed(
        &mut self,
        project: &str,
        slug: &str,
        to_context: bool,
        results: Vec<(String, Result<(), String>)>,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let names = self.projects.names(feature);
        let labels: HashMap<String, String> = (results.iter())
            .map(|(key, _)| {
                let label = (feature.repo(key)).map_or_else(|| key.clone(), |r| names.label(r));
                (key.clone(), label)
            })
            .collect();
        let auto = feature.auto_title();
        let title = feature.title.clone();
        let change = ShipChange::ReposRemoved {
            to_context,
            results,
        };
        let removed = self.shipped_change::<Option<Removed>>(project, slug, change);
        let Some(Removed {
            gone,
            failed,
            left_out,
        }) = removed
        else {
            return;
        };
        let label = |key: &String| labels.get(key).cloned().unwrap_or_else(|| key.clone());
        let named: Vec<String> = gone.iter().map(label).collect();
        let failed: Vec<String> = (failed.iter())
            .map(|(key, why)| {
                tracing::warn!("removing {key} from feature {project}/{slug}: {why}");
                format!("{}: {why}", label(key))
            })
            .collect();
        if !gone.is_empty() {
            crate::features::pr::review::brief_drops(project, slug, &left_out);
            self.follow_auto_title(project, slug, auto);
            self.show_success(match to_context {
                true => context_text(&named.join(", ")),
                false => format!(
                    "\u{201c}{title}\u{201d} no longer holds {}",
                    named.join(", ")
                ),
            });
            self.rebuild_feature_graphs(project, slug);
        }
        if let Some(key) = gone.first() {
            self.out.push(crate::flow::engine::Effect::SelectRepo {
                project: project.to_owned(),
                slug: slug.to_owned(),
                key: key.clone(),
            });
        }
        if !failed.is_empty() {
            self.show_error(format!("Couldn't remove {}", failed.join("; ")));
        }
        self.probe_feature(project, slug);
    }

    /// Review `slug`'s title follows its pull requests while it was the one
    /// they gave it (`auto`, before the change): retitled, a desktop's
    /// workspace follows.
    pub(crate) fn follow_auto_title(&mut self, project: &str, slug: &str, auto: Option<String>) {
        let Some(f) = self.feature(project, slug) else {
            return;
        };
        let new = f.auto_title();
        if auto.is_some_and(|a| a == f.title)
            && let Some(new) = new.filter(|n| *n != f.title)
        {
            let change = crate::features::pr::change::PrChange::Title { title: new.clone() };
            let old: String =
                serde_json::from_value(self.change_pr(project, slug, change)).unwrap_or_default();
            self.out.push(crate::flow::engine::Effect::ReviewRetitled {
                slug: slug.to_owned(),
                old,
                title: new,
            });
        }
    }

    /// Build feature `slug`'s code graphs again, its repositories having
    /// changed; a build running now read the old ones, so this one follows it.
    pub(crate) fn rebuild_feature_graphs(&mut self, project: &str, slug: &str) {
        if self.busy_with(project, slug, Job::Graph).is_some() {
            let key = (project.to_owned(), slug.to_owned());
            self.jobs.graphs_again.insert(key);
            return;
        }
        self.refresh_feature_graphs(project, slug, false);
    }
}
