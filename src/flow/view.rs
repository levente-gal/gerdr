//! The flow view (ADR 0016): what a client holds of the flow, and what the
//! flow daemon's engine keeps current for it.

use std::collections::{BTreeMap, HashMap};

use super::{Held, Version};
use crate::features::{Features, Mirror};

/// The records, the mirror and the flow settings, as the flow daemon has
/// them. A client reads it and changes the flow only by commands.
#[derive(Default)]
pub struct View {
    /// The features, by project.
    pub features: Features,
    /// What the flow daemon's flow has under way, as it last said: the
    /// daemon's own engine keeps it empty until it keeps it current.
    pub mirror: Mirror,
    /// The agent CLIs installed, as the launcher found them.
    pub cli_agents: Vec<crate::agents::cli::CliAgent>,
    /// The skills feature stages name, from the config file's `[skills]`.
    pub skills: crate::feature::skills::Settings,
    /// Which agent fix rounds suggest, from the config file's `[fixes]`.
    pub fixes: crate::config::FixesSettings,
    /// Linear, if set up: issues are taken and given back there.
    pub linear: Option<crate::config::Linear>,
    /// The version each record in `features` was taken at: only the
    /// view's own `take_*` read or change it.
    pub(crate) versions: Versions,
    /// Each project's GitHub state as the daemon last sent it, with its
    /// version (ADR 0033): only `take_github` changes it.
    pub github: BTreeMap<String, (Version, crate::github::state::GithubState)>,
}

/// The version of each record a view holds, by project and slug.
#[derive(Default)]
pub(crate) struct Versions(HashMap<(String, String), Version>);

impl View {
    /// Take the flow settings from the settings file as it is now: the rest
    /// of it is the caller's.
    pub(crate) fn take_settings(&mut self) -> crate::config::Settings {
        let mut settings = crate::config::load();
        self.cli_agents = crate::agents::cli::installed(&settings.agents);
        self.skills = std::mem::take(&mut settings.skills);
        self.fixes = std::mem::take(&mut settings.fixes);
        self.linear = settings.linear.take();
        settings
    }

    /// Take project `project`'s records as the daemon read them, in place
    /// of those held.
    pub(crate) fn take_loaded(&mut self, project: &str, held: Vec<Held>) {
        self.versions.0.retain(|(p, _), _| p != project);
        let features = (held.into_iter())
            .map(|held| {
                let key = (held.feature.project.clone(), held.feature.slug.clone());
                self.versions.0.insert(key, held.version);
                held.feature
            })
            .collect();
        self.features.all.insert(project.to_owned(), features);
    }

    /// Know the versions `held` are at, keeping the records held: those
    /// of a daemon started again, which took them as they are here.
    pub(crate) fn know_versions(&mut self, held: Vec<Held>) {
        for held in held {
            let key = (held.feature.project, held.feature.slug);
            self.versions.0.insert(key, held.version);
        }
    }

    /// Take record `held` the daemon sent, unless one as new is held or
    /// its project isn't: whether it was taken. What only a client knows of
    /// the record it replaces is kept (`Feature::keep_unsaved`).
    pub(crate) fn take_record(&mut self, held: Held) -> bool {
        let key = (held.feature.project.clone(), held.feature.slug.clone());
        // A daemon counts its changes from its start: one of the same
        // start no later than what is held came late.
        let late = (self.versions.0.get(&key))
            .is_some_and(|v| v.boot == held.version.boot && v.n >= held.version.n);
        if late {
            return false;
        }
        let Some(all) = self.features.all.get_mut(&key.0) else {
            return false;
        };
        self.versions.0.insert(key.clone(), held.version);
        let mut feature = held.feature;
        match all.iter_mut().find(|f| f.slug == key.1) {
            Some(here) => {
                feature.keep_unsaved(here);
                *here = feature;
            }
            None => all.push(feature),
        }
        true
    }

    /// Take project `project`'s GitHub state the daemon sent, unless one as
    /// new is held: whether it was taken.
    pub(crate) fn take_github(
        &mut self,
        project: &str,
        version: Version,
        state: crate::github::state::GithubState,
    ) -> bool {
        let late = (self.github.get(project))
            .is_some_and(|(v, _)| v.boot == version.boot && v.n >= version.n);
        if late {
            return false;
        }
        self.github.insert(project.to_owned(), (version, state));
        self.github_to_probes(project);
        true
    }

    /// Project `project`'s features' last probes show their pull requests
    /// and base CI as its GitHub state has them: the pages read them there.
    pub(crate) fn github_to_probes(&mut self, project: &str) {
        let read = self.github.get(project).map(|(_, state)| &state.features);
        self.features.took_github(project, read);
    }

    /// Project `project`'s GitHub state, as last sent; empty before one was.
    pub fn github(&self, project: &str) -> Option<&crate::github::state::GithubState> {
        self.github.get(project).map(|(_, state)| state)
    }

    /// Feature `slug` of `project` isn't written on this machine any more:
    /// whether one was held. A record of it sent later is taken again.
    pub(crate) fn take_gone(&mut self, project: &str, slug: &str) -> bool {
        let key = (project.to_owned(), slug.to_owned());
        self.versions.0.remove(&key);
        let Some(all) = self.features.all.get_mut(project) else {
            return false;
        };
        let before = all.len();
        all.retain(|f| f.slug != slug);
        all.len() != before
    }

    /// Take the mirror the daemon sent: whether the features of other
    /// machines shown here changed.
    pub(crate) fn take_mirror(&mut self, mirror: Mirror) -> bool {
        self.features.seen = mirror.seen.clone();
        self.features.code_here = mirror.code_here.iter().cloned().collect();
        let mut viewed = mirror.viewed.clone();
        for f in viewed.values_mut().flatten() {
            f.writer = (mirror.writers.iter())
                .find(|((p, s), _)| *p == f.project && *s == f.slug)
                .map(|(_, writer)| writer.clone());
        }
        let changed = self.features.viewed != viewed;
        self.features.viewed = viewed;
        self.mirror = mirror;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::Feature;

    fn held(slug: &str, title: &str, boot: u64, n: u64) -> Held {
        Held {
            feature: Feature {
                project: "p".into(),
                slug: slug.into(),
                title: title.into(),
                ..Default::default()
            },
            version: Version { boot, n },
        }
    }

    fn title(view: &View, slug: &str) -> Option<String> {
        (view.features.all.get("p")?.iter())
            .find(|f| f.slug == slug)
            .map(|f| f.title.clone())
    }

    #[test]
    fn a_record_is_taken_only_when_newer() {
        let mut view = View::default();
        view.take_loaded("p", vec![held("a", "One", 1, 3)]);
        assert!(!view.take_record(held("a", "Same", 1, 3)));
        assert!(!view.take_record(held("a", "Late", 1, 2)));
        assert_eq!(title(&view, "a").as_deref(), Some("One"));
        assert!(view.take_record(held("a", "Two", 1, 4)));
        // A daemon started again counts anew.
        assert!(view.take_record(held("a", "Restarted", 2, 1)));
        assert!(view.take_record(held("b", "Bee", 2, 2)));
        assert_eq!(title(&view, "a").as_deref(), Some("Restarted"));
        assert_eq!(title(&view, "b").as_deref(), Some("Bee"));
    }

    #[test]
    fn what_only_the_client_knows_of_a_record_stays() {
        let mut view = View::default();
        view.take_loaded("p", vec![held("a", "One", 1, 1)]);
        view.features.all.get_mut("p").unwrap()[0].writer = Some("m1".into());
        assert!(view.take_record(held("a", "Two", 1, 2)));
        assert_eq!(view.features.all["p"][0].writer.as_deref(), Some("m1"));
    }

    #[test]
    fn a_record_of_a_project_not_loaded_is_not_taken() {
        let mut view = View::default();
        assert!(!view.take_record(held("a", "One", 1, 1)));
        assert!(view.features.all.is_empty());
    }

    #[test]
    fn a_record_gone_is_taken_again_when_sent() {
        let mut view = View::default();
        view.take_loaded("p", vec![held("a", "One", 1, 5)]);
        assert!(view.take_gone("p", "a"));
        assert!(!view.take_gone("p", "a"));
        assert_eq!(title(&view, "a"), None);
        assert!(view.take_record(held("a", "Back", 1, 5)));
        assert_eq!(title(&view, "a").as_deref(), Some("Back"));
    }

    #[test]
    fn loading_again_forgets_what_was_held() {
        let mut view = View::default();
        view.take_loaded("p", vec![held("a", "One", 1, 5)]);
        view.take_loaded("p", vec![held("b", "Bee", 1, 1)]);
        assert_eq!(title(&view, "a"), None);
        assert!(view.take_record(held("a", "Again", 1, 2)));
    }

    #[test]
    fn the_mirror_names_each_viewed_feature_s_writer() {
        let mut view = View::default();
        let mut mirror = Mirror::default();
        mirror
            .viewed
            .insert("p".into(), vec![held("a", "There", 1, 1).feature]);
        mirror.writers.push((("p".into(), "a".into()), "m1".into()));
        assert!(view.take_mirror(mirror.clone()));
        assert_eq!(view.features.viewed["p"][0].writer.as_deref(), Some("m1"));
        assert!(!view.take_mirror(mirror));
    }
}
