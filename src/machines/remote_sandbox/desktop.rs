//! What a gerdr with a window adds to `remote_sandbox`.

use super::*;
use crate::features::Done;
use crate::{Gerdr, features::stages::gerdr_sandbox::local_port};

impl Gerdr {
    pub(crate) fn left_stack_place(
        &self,
        left: &gerdr_sandbox::LeftStack,
    ) -> (Result<Host, String>, Option<std::path::PathBuf>) {
        self.machines.left_stack_place(left)
    }

    pub(crate) fn report_left_there(&self) {
        self.machines.report_left_there();
    }

    /// The ports of `feature`'s sandbox on another machine relayed here, and
    /// those that can't be had here (see `ClientPage::sandbox_ports`).
    pub(crate) fn sandbox_ports(&self, feature: &Feature) -> (Vec<u16>, Vec<u16>) {
        (self.machines.sandbox_seen(feature)).map_or_else(Default::default, |s| (s.here, s.taken))
    }

    /// The machine `feature`'s sandbox runs on, if that's another and it runs.
    fn seen_sandbox(feature: &Feature) -> Option<(&str, &SandboxRun)> {
        let run = feature.sandbox.as_ref().filter(|r| r.alive())?;
        Some((run.machine.as_deref()?, run))
    }

    /// What it takes to take down the sandbox `run` of `feature`, which is removed.
    pub(crate) fn sandbox_removal(&self, feature: &Feature, run: &SandboxRun) -> SandboxRemoval {
        (self.machines).sandbox_removal(&self.projects, feature, run)
    }

    /// Machine `id` is back: what removed features left on it goes.
    pub(crate) fn clean_left_there(&mut self, id: &str) {
        for (file, feature) in left_records(id) {
            let Some(run) = feature.sandbox.clone() else {
                continue;
            };
            let removal = self.sandbox_removal(&feature, &run);
            let title = feature.title.clone();
            let name = self.machines.machine_name(id);
            self.feature_work(None, move |_| Done::SandboxLeftGone {
                result: removal.remove(),
                file,
                title,
                name,
            });
        }
    }

    /// The titles of the features whose sandboxes this gerdr answers for on machine
    /// `name`: those running there, and those of removed features waiting for it.
    pub(crate) fn sandboxes_on(&self, name: &str) -> Vec<String> {
        let mut titles = Vec::new();
        for (id, _) in (self.machines.names.iter()).filter(|(_, called)| *called == name) {
            let runs = (self.view.features.all.values().flatten()).filter(|f| {
                (f.sandbox.as_ref()).is_some_and(|run| run.machine.as_deref() == Some(id))
            });
            titles.extend(runs.map(|f| f.title.clone()));
            titles.extend(left_records(id).into_iter().map(|(_, f)| f.title));
        }
        titles.sort();
        titles.dedup();
        titles
    }

    /// What a removed feature left on a machine went, or still can't.
    pub(crate) fn sandbox_left_gone(
        &mut self,
        file: &std::path::Path,
        title: &str,
        name: &str,
        result: Result<(), String>,
    ) {
        if let Err(why) = result {
            // It is tried again when that machine is next back.
            tracing::warn!("what the sandbox of {title} left on {name}: {why}");
            return self.show_warning(format!(
                "The sandbox of \u{201c}{title}\u{201d} is still on {name}: {why}"
            ));
        }
        if let Err(err) = std::fs::remove_file(file) {
            tracing::warn!("removing {}: {err}", file.display());
        }
        crate::problems::forget(gerdr_sandbox::PROBLEMS, &left_text(title, name));
        self.show_success(format!(
            "The sandbox of \u{201c}{title}\u{201d} is gone from {name}"
        ));
    }

    /// Ask each machine how the sandboxes on it stand, those not asked of through
    /// the machine writing them, and put what's known in their records.
    pub(crate) fn sandbox_places_tick(&mut self) {
        let features = (self.view.features.all.values().flatten())
            .chain(self.view.features.viewed.values().flatten());
        let mut asked: BTreeMap<String, Vec<(String, String, SandboxRun)>> = BTreeMap::new();
        let mut wanted: BTreeSet<(String, String)> = BTreeSet::new();
        for feature in features.filter(|f| f.status == Status::Open) {
            let Some(run) = feature.sandbox.as_ref() else {
                continue;
            };
            let Some(id) = run.machine.as_deref() else {
                continue;
            };
            if feature.writer.as_deref() == Some(id) {
                continue;
            }
            let key = (feature.project.clone(), feature.slug.clone());
            wanted.insert(key.clone());
            if sandbox_run::to_ask_there(run) {
                let (project, slug) = key;
                asked
                    .entry(id.to_owned())
                    .or_default()
                    .push((project, slug, run.clone()));
            }
        }
        let links = (self.machines.links.values()).filter_map(|link| link.work.as_ref());
        let up: BTreeSet<String> = links.clone().map(|work| work.id.clone()).collect();
        for work in links {
            work.ask_sandboxes(asked.remove(&work.id).unwrap_or_default());
        }
        (self.machines.sandboxes_there)
            .retain(|key, (id, _)| wanted.contains(key) && up.contains(id));
        let known = &self.machines.sandboxes_there;
        let features = (self.view.features.all.values_mut().flatten())
            .chain(self.view.features.viewed.values_mut().flatten());
        for feature in features {
            let key = (feature.project.clone(), feature.slug.clone());
            let Some(run) = feature.sandbox.as_mut().filter(|run| run.machine.is_some()) else {
                continue;
            };
            if feature.writer.is_some() && feature.writer == run.machine {
                continue;
            }
            run.elsewhere = Some(
                known
                    .get(&key)
                    .map_or_else(Elsewhere::default, |(_, there)| there.clone()),
            );
        }
    }

    /// Open what's asked for of the sandboxes running elsewhere, and close what
    /// no longer is. It follows what is so: it opens again after a lost link or a
    /// restart, with the page still there.
    pub(crate) fn sandbox_views_tick(&mut self) {
        let wanted: Vec<(String, String)> = (self.view.features.viewed.values().flatten())
            .chain(self.view.features.all.values().flatten())
            .filter(|f| f.status == Status::Open)
            .filter(|f| {
                Self::seen_sandbox(f).is_some_and(|(id, _)| self.machines.work_of(id).is_some())
                    && (self.feature_workspace(&f.project, &f.slug))
                        .and_then(|w| self.workspaces.get(w))
                        .is_some_and(has_local_page)
            })
            .map(|f| (f.project.clone(), f.slug.clone()))
            .collect();
        self.machines
            .sandboxes
            .retain(|key, _| wanted.contains(key));
        for (project, slug) in wanted {
            self.follow_sandbox(&project, &slug);
        }
    }

    /// Bring the ports open here of feature `slug`'s sandbox elsewhere in line.
    /// Those just said to be taken.
    fn follow_sandbox(&mut self, project: &str, slug: &str) -> Vec<(u16, String)> {
        let Some(feature) = self.feature(project, slug) else {
            return Vec::new();
        };
        let Some((id, run)) = Self::seen_sandbox(feature) else {
            return Vec::new();
        };
        let Some(reach) = self
            .machines
            .work_of(id)
            .map(crate::machines::work::Work::reach)
        else {
            return Vec::new();
        };
        let Some(holder) = run.holder.as_ref().map(|h| h.pid) else {
            return Vec::new();
        };
        let name = self.machines.machine_name(id);
        let (title, ports) = (feature.title.clone(), run.listening());
        let key = (project.to_owned(), slug.to_owned());
        let view = (self.machines.sandboxes.entry(key))
            .or_insert_with(|| SandboxView::new(&title, holder));
        if view.holder != holder {
            *view = SandboxView::new(&title, holder);
        }
        let newly = view.follow(&reach, &ports, &relay_over);
        let missing = view.missing.0.load(Ordering::Relaxed) && !view.said_missing;
        view.said_missing |= missing;
        for (_, text) in &newly {
            crate::problems::report(gerdr_sandbox::PROBLEMS, text.clone());
            self.show_warning(text.clone());
        }
        if missing {
            let text = format!(
                "The sandbox of \u{201c}{title}\u{201d} can't be reached from here: {name} needs bash and nsenter for that"
            );
            tracing::warn!("{text}");
            self.show_error(text);
        }
        newly
    }

    /// Open feature `slug`'s sandbox's app, which runs on machine `id`:
    /// its ports open here first, and a page opens on one that is really its own.
    pub(crate) fn open_seen_sandbox_app(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        page: usize,
    ) {
        let name = self.machines.machine_name(id);
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let Some(run) = Self::seen_sandbox(feature).map(|(_, run)| run.clone()) else {
            return self.show_warning(format!("The sandbox isn't running on {name}"));
        };
        if self.machines.work_of(id).is_none() {
            return self.show_warning(format!("Connect {name} to open its sandbox's app"));
        }
        let ports = run.listening();
        let set = self.set_sandbox_url(project);
        let Some(url) =
            crate::features::stages::gerdr_sandbox::sandbox_url(&run, page, &ports, set.as_deref())
        else {
            return self.warn_nothing_listens(project, slug, &run, page);
        };
        let said = self.follow_sandbox(project, slug);
        let key = (project.to_owned(), slug.to_owned());
        let taken = local_port(&url).and_then(|port| {
            let view = self.machines.sandboxes.get(&key)?;
            Some((port, view.taken.get(&port)?.clone()))
        });
        // It would show what holds that port here, as if it were the sandbox.
        if let Some((port, text)) = taken {
            if !said.iter().any(|(p, _)| *p == port) {
                self.show_warning(text);
            }
            return;
        }
        self.sandbox_shown(project, slug);
        self.open_feature_page(project, slug, url);
    }

    /// Show the terminals of feature `slug`'s sandbox, which runs on another
    /// machine, each in a tab here. Closing those only ends the view.
    pub(crate) fn show_sandbox_terminals(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let on = feature.sandbox.as_ref().and_then(|run| run.machine.clone());
        let Some(id) = on.or_else(|| feature.writer.clone()) else {
            return;
        };
        let panes = (feature.sandbox.as_ref()).map_or_else(Vec::new, |run| run.panes.clone());
        let kept = feature.sandbox.as_ref().is_some_and(|run| run.kept);
        let name = self.machines.machine_name(&id);
        if panes.is_empty() {
            return self.show_warning(format!("The sandbox has no terminals on {name}"));
        }
        // Tabs of gerdr there, known only by what it says: never a pane of the
        // worker session there that happens to have that name.
        let now = crate::feature::now();
        let told = |pane: &String| {
            self.view
                .features
                .seen
                .get(pane)
                .is_some_and(|s| s.stands(now))
        };
        if kept && !panes.iter().all(told) {
            return self.show_warning(format!(
                "gerdr on {name} isn't saying how the sandbox's terminals stand: open it there"
            ));
        }
        for pane in panes {
            if !self.show_machine_pane(&pane) {
                // It said why, and the others would say the same.
                return;
            }
        }
    }
}

/// Whether `ws`'s tabs show a page on `localhost`, or are about to.
fn has_local_page(ws: &crate::Workspace) -> bool {
    crate::github::ci_watch::showing(ws, is_local_page).is_some()
}
