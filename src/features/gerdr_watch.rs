//! `Gerdr`'s side of features: the patch watch, probes and reads of their code.

#[cfg(feature = "desktop")]
mod desktop;

use super::*;

impl crate::flow::engine::Engine {
    /// The models feature `slug`'s agents use, as last read: kept with their
    /// runs. A run started since the read isn't the one it was of.
    fn feature_models_are(
        &mut self,
        project: &str,
        slug: &str,
        models: BTreeMap<Stage, (u32, String)>,
    ) {
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let mut changed = false;
        for (stage, (n, model)) in models {
            if let Some(run) = f.runs.get_mut(&stage).filter(|r| r.n == n)
                && run.model.as_ref() != Some(&model)
            {
                run.model = Some(model);
                changed = true;
            }
        }
        if changed {
            self.save_feature(project, slug);
        }
    }

    /// The criteria of feature `slug` are as last read from its brief:
    /// Manual test is to do again when they changed (`Feature::criteria_read`),
    /// and the toast says so.
    fn feature_criteria_are(&mut self, project: &str, slug: &str) {
        let criteria = self.criteria(project, slug).to_vec();
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        if !feature.criteria_read(&criteria, feature::now()) {
            return;
        }
        let title = feature.title.clone();
        tracing::info!("criteria of {project}/{slug} changed: Manual test to do again");
        self.save_feature(project, slug);
        self.feature_cursor_to_current_of(project, slug);
        self.show_warning(format!(
            "The acceptance criteria of \u{201c}{title}\u{201d} changed: back to Manual test"
        ));
    }
}

impl crate::flow::engine::Engine {
    /// The patch watch, run by the daemon each tick: probe the features
    /// a desktop shows (`shown`) every `PANEL_EVERY`, and the watched ones
    /// as often as `watch_every` says, unless probed since or one runs.
    pub(crate) fn watch_tick(&mut self, shown: &BTreeSet<(String, String)>) {
        let mut due: Vec<_> = (shown.iter())
            .map(|(project, slug)| (project.clone(), slug.clone(), PANEL_EVERY))
            .collect();
        for (project, all) in &self.view.features.all {
            for feature in all.iter().filter(|f| watched(f)) {
                due.push((project.clone(), feature.slug.clone(), watch_every(feature)));
            }
        }
        let now = Instant::now();
        // The timer's own jitter doesn't skip a round.
        let slack = Duration::from_secs(1);
        for (project, slug, every) in due {
            let probed = self
                .view
                .features
                .probes
                .get(&(project.clone(), slug.clone()));
            let fresh = probed
                .and_then(|p| p.at)
                .is_some_and(|at| now.duration_since(at) + slack < every);
            if !fresh && !probed.is_some_and(|p| p.running) {
                self.probe_feature(&project, &slug);
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// Probe open feature `slug` of `project` off the thread (see
    /// `ship::probe`); one running already goes again once it is back.
    pub(crate) fn probe_feature(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        // The brief may have changed: its criteria are read again. A finished
        // feature's page shows them too.
        self.view.load_criteria(project, slug);
        if feature.status != Status::Open && !feature.ships_more() {
            self.probe_finished(project, slug, &feature);
            return;
        }
        if self.feature_sender().is_none() {
            return;
        }
        let modes = self.projects.workflows(&feature, |w| w.ship);
        let probed = self
            .view
            .features
            .probes
            .entry((project.to_owned(), slug.to_owned()))
            .or_default();
        if probed.running {
            probed.again = true;
            return;
        }
        probed.running = true;
        let now = Instant::now();
        probed.at = Some(now);
        // Its pull requests, and the CI of bases it pushed lately, once a
        // while: gh asks GitHub.
        let secs = feature::now();
        let has_prs =
            feature.ships() && (feature.ship_log().iter()).any(|d| d.step == ShipStep::OpenPr);
        let pushed_base = !ship::base_pushes(&feature, secs).is_empty();
        let due = (has_prs || pushed_base)
            && probed
                .prs_at
                .is_none_or(|at| now.duration_since(at) >= PRS_EVERY);
        if due {
            probed.prs_at = Some(now);
        }
        let (read_prs, read_base_ci) = (due && has_prs, due && pushed_base);
        let fetch = fetches_bases(&feature)
            && probed
                .fetch_at
                .is_none_or(|at| now.duration_since(at) >= FETCH_EVERY);
        if fetch {
            probed.fetch_at = Some(now);
        }
        let data = store::dir(None, project, slug);
        // The page of the stage it is at tells the skills its stages still
        // to run lack, here. Another machine is asked once since start: the
        // prompts of its stages name the skills it has.
        let at_stage = feature.current().is_some();
        let known = &self.view.features.skills_there;
        let unknown = |ask: &feature::skills::Ask| match &ask.on {
            feature::skills::On::There(remote) => !known.contains_key(&remote.id),
            _ => false,
        };
        let skill_asks = match feature.writer {
            Some(_) => Vec::new(),
            None => (self.skill_asks(&feature).into_iter())
                .filter(|ask| at_stage || unknown(ask))
                .collect(),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        let source = self.view.skills.source.clone();
        self.feature_work(None, move |_| {
            let here = crate::projects::data_dir();
            let skills = feature::skills::check(&here, &source, &skill_asks);
            Done::Probed {
                probe: Box::new(match feature.writer {
                    Some(_) => Probe {
                        docs: feature::page::read_docs(&data).with_comment_fixes(&data, &feature),
                        ..ship::probe_seen(&feature)
                    },
                    None => Probe {
                        docs: feature::page::read_docs(&data).with_comment_fixes(&data, &feature),
                        models: feature::agents::read_models(&feature),
                        contexts: crate::ai_work::context::read_contexts(&feature, &data),
                        prs: read_prs.then(|| ship::read_prs(&feature, "gh")),
                        base_ci: read_base_ci.then(|| ship::read_base_ci(&feature, secs)),
                        bases: match feature.ships() || fetch {
                            true => ship::read_bases(&feature, fetch),
                            false => BTreeMap::new(),
                        },
                        resolution: ship::read_resolution(&feature, &data),
                        skills,
                        ..ship::probe(&feature, &modes)
                    },
                }),
                project,
                slug,
            }
        });
    }

    /// Read finished `feature` (`slug` of `project`) for its tab: its
    /// stage files and line counts only (`ship::probe_finished`). Its code
    /// isn't watched any more, nor its hooks made sure of.
    fn probe_finished(&mut self, project: &str, slug: &str, feature: &Feature) {
        if self.feature_sender().is_none() {
            return;
        }
        let probed = self
            .view
            .features
            .probes
            .entry((project.to_owned(), slug.to_owned()))
            .or_default();
        if probed.running {
            return;
        }
        probed.running = true;
        probed.at = Some(Instant::now());
        let data = store::dir(None, project, slug);
        let (project, slug, feature) = (project.to_owned(), slug.to_owned(), feature.clone());
        self.feature_work(None, move |_| Done::Probed {
            probe: Box::new(Probe {
                docs: feature::page::read_docs(&data).with_comment_fixes(&data, &feature),
                models: feature::agents::read_models(&feature),
                // Its last agents may have closed as it finished.
                contexts: match feature.writer {
                    Some(_) => BTreeMap::new(),
                    None => crate::ai_work::context::read_contexts(&feature, &data),
                },
                ..ship::probe_finished(&feature)
            }),
            project,
            slug,
        });
    }

    /// Mark bound stage `stage` of feature `slug` done once its code is
    /// read off the thread (see `feature_read`).
    pub(crate) fn read_and_tick(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{}\u{201d} is busy; try again once it is done",
                feature.title
            ));
        }
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::Read,
            repo: None,
            what: format!("Checking \u{201c}{}\u{201d}", feature.title),
        };
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::Read {
            result: patch::read(&feature),
            project,
            slug,
            stage,
        });
    }
}

impl crate::flow::engine::Engine {
    /// The code of feature `slug` is `patch`'s now: the marks that no
    /// longer hold go, and the toast says so (`Feature::code_read`). The
    /// fixes Manual test asked for leave them, and Verify runs on them.
    pub(crate) fn feature_code_is(&mut self, project: &str, slug: &str, patch: &str) {
        // Shipping: its own renames are its to mark (`feature_shipped`),
        // and it reads the code again once through.
        if self.busy_with(project, slug, Job::Ship).is_some() {
            return;
        }
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        match feature.code_read(patch, feature::now()) {
            CodeIs::Merging => {}
            CodeIs::FixesLanded => self.fixes_landed(project, slug, patch),
            CodeIs::Holds { saved } => {
                if saved {
                    self.save_feature(project, slug);
                }
                // Checks held while an agent fixed a review run once it is done.
                self.due_checks_read(project, slug, false);
            }
            CodeIs::Changed { stage, own, pr } => {
                self.save_feature(project, slug);
                self.feature_cursor_to_current_of(project, slug);
                if !own {
                    self.show_warning(changed_text(&title, stage));
                }
                // No Build agent marks a review's Build done, which starts the checks.
                self.due_checks_read(project, slug, pr && stage == Stage::Verify);
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// A probe of feature `slug` of `project` is back: its code changed
    /// sends it back, its squash merged makes it done (`Features::probed`).
    pub(super) fn feature_probed(&mut self, project: &str, slug: &str, mut probe: Probe) {
        self.feature_models_are(project, slug, std::mem::take(&mut probe.models));
        let milestones = probe.docs.milestones.get(&Stage::Build);
        if let Some(f) = self.feature_mut(project, slug)
            && f.contexts_read(&probe.contexts, milestones.map_or(&[], Vec::as_slice))
        {
            self.save_feature(project, slug);
        }
        (self.view.features.skills_there).append(&mut probe.skills.there);
        let key = (project.to_owned(), slug.to_owned());
        // Written elsewhere, what its code says is for its writer to act on.
        let open = (self.feature(project, slug))
            .is_some_and(|f| f.status == Status::Open && f.writer.is_none());
        for effect in self.view.features.probed(&key, probe, open, &mut self.jobs) {
            match effect {
                ProbeEffect::ClearBaseProblem => {
                    crate::problems::clear_at(BASE_PROBLEM, &format!("{project}/{slug}"));
                }
                ProbeEffect::BasesRead { was, sits } => {
                    let toasts =
                        (self.view.features).feature_bases_read(project, slug, &was, &sits);
                    for (text, then) in toasts {
                        let button = Some(("Use as base".into(), then));
                        self.toast_with(text, crate::ui::toast::Level::Warning, button);
                    }
                }
                ProbeEffect::ResolutionRead { found, patch } => {
                    self.resolution_read(project, slug, &found, patch.as_deref());
                }
                // The desktop keeps the keyboard on its card (`Done::Probed`).
                ProbeEffect::ReselectCard => {}
                ProbeEffect::RoundsRead { heads, at } => {
                    if (self.feature_mut(project, slug)).is_some_and(|f| f.rounds_read(&heads, at))
                    {
                        self.save_feature(project, slug);
                        // Fixes made with no code changed may have settled.
                        self.feature_findings_changed(project, slug);
                    }
                }
                ProbeEffect::CodeIs(patch) => {
                    self.feature_code_is(project, slug, &patch);
                    self.feature_criteria_are(project, slug);
                }
                ProbeEffect::Merged(patch) => self.feature_merged(project, slug, patch.as_deref()),
                ProbeEffect::Summary => {
                    let data = store::dir(None, project, slug);
                    if !self.jobs.summary_tried.contains(&key)
                        && (self.feature(project, slug)).is_some_and(|f| {
                            crate::features::shipping::summary::wants_summary(f, &data)
                        })
                    {
                        self.jobs.summary_tried.insert(key.clone());
                        self.write_ship_summary(project, slug, false);
                    }
                }
                ProbeEffect::ProbeAgain => self.probe_feature(project, slug),
                ProbeEffect::AskShip => self.ask_ship_checked(project, slug, true),
                ProbeEffect::ShipsMore { merged, patch, ask } => {
                    if !(self.feature(project, slug)).is_some_and(Feature::ships_more) {
                        continue;
                    }
                    if merged {
                        self.feature_merged(project, slug, patch.as_deref());
                    }
                    if ask {
                        self.ask_ship_checked(project, slug, true);
                    }
                }
            }
        }
    }

    /// The squash of feature `slug` is merged: Ship is done
    /// (`Feature::squash_merged`).
    fn feature_merged(&mut self, project: &str, slug: &str, patch: Option<&str>) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(Merged {
            finishing,
            title,
            bases,
            local,
        }) = feature.squash_merged(feature::now(), patch)
        else {
            return;
        };
        self.save_feature(project, slug);
        if let Some(local) = local {
            self.show_warning(local);
        }
        self.feature_cursor_to_current_of(project, slug);
        let text = format!("\u{201c}{title}\u{201d} is merged: done");
        // Pushed here, not in the tab: a tab closing with the workspace would
        // take a failed push's words with it. What follows waits for it.
        if !bases.is_empty() {
            self.show_success(format!("{text}; pushing"));
            let busy = Busy {
                project: project.to_owned(),
                slug: slug.to_owned(),
                job: Job::Ship,
                repo: None,
                what: format!("Pushing what \u{201c}{title}\u{201d} merged"),
            };
            let (project, slug) = (project.to_owned(), slug.to_owned());
            return self.feature_work(Some(busy), move |_| Done::BasesPushed {
                results: (bases.iter())
                    .map(|repo| (repo.key(), repo.base.clone(), ship::push_base(repo)))
                    .collect(),
                finishing,
                project,
                slug,
            });
        }
        if finishing {
            self.after_ship(project, slug);
        }
        self.show_shipped(project, slug, text);
    }

    /// The bases feature `slug` merged into went to origin, or some didn't.
    pub(super) fn bases_pushed(
        &mut self,
        project: &str,
        slug: &str,
        results: Vec<(String, String, Result<String, String>)>,
        finishing: bool,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let now = feature::now();
        let mut failed = None;
        let mut went = Vec::new();
        for (key, base, result) in results {
            match result {
                Ok(sha) => {
                    feature.log(now, format!("Pushed {base} of {key}"));
                    feature.ship_ran(feature::ShipDone {
                        at: now,
                        repo: key.clone(),
                        step: ShipStep::PushBase,
                        sha: Some(sha),
                        url: None,
                        undone: None,
                    });
                    went.push(format!("{base} of {key}"));
                }
                Err(why) => {
                    let text = format!("Couldn't push {base} of {key}: {why}");
                    feature.log(now, text.clone());
                    tracing::warn!("shipping feature {project}/{slug}: {text}");
                    failed.get_or_insert(text);
                }
            }
        }
        if let Some(why) = &failed {
            feature.shipping.problem = Some(feature::ShipProblem {
                at: now,
                why: why.clone(),
                on_github: false,
            });
        }
        self.save_feature(project, slug);
        if finishing {
            self.after_ship(project, slug);
        }
        if let Some(text) = failed {
            return self.ship_failed(project, slug, format!("\u{201c}{title}\u{201d}: {text}"));
        }
        let text = format!("Pushed {} for \u{201c}{title}\u{201d}", went.join(", "));
        self.show_shipped(project, slug, text);
    }

    /// The code of feature `slug` is read to mark `stage` done: done on
    /// that code, unless it has changes not committed, or `stage` is no
    /// longer the current one. AI review is marked by gerdr, once no
    /// finding holds up.
    pub(super) fn feature_read(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        result: Result<Reading, String>,
    ) {
        let reading = match result {
            Ok(reading) => reading,
            Err(why) => {
                tracing::warn!("reading the code of feature {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't mark {} done: {why}", stage.label()));
            }
        };
        if !reading.dirty.is_empty() {
            return self.show_warning(format!(
                "Commit the changes in {} first",
                reading.dirty.join(", ")
            ));
        }
        self.feature_code_is(project, slug, &reading.patch);
        let still = self
            .feature(project, slug)
            .is_some_and(|f| f.status == Status::Open && f.current() == Some(stage));
        let review = self.feature(project, slug).and_then(|f| f.review.as_ref());
        let read_in = review.is_some();
        let open = review.map_or(0, |r| r.open());
        match stage {
            _ if !still => {}
            Stage::AiReview if !read_in => {
                self.show_warning("AI review has no findings read in yet".into());
            }
            Stage::AiReview if open > 0 => {
                let title = self.feature(project, slug).map_or("", |f| f.title.as_str());
                let text = format!(
                    "AI review of \u{201c}{title}\u{201d} still has {}",
                    plural(open, "finding")
                );
                self.show_warning(text);
            }
            Stage::AiReview => self.tick_feature(project, slug, Some(&reading.patch), "gerdr"),
            Stage::ManualTest if !self.criteria(project, slug).is_empty() => {
                let criteria = self.criteria(project, slug).to_vec();
                let passed = self
                    .feature(project, slug)
                    .is_some_and(|f| feature::manual::all_passed(f.manual.as_ref(), &criteria));
                let fixed = (self.feature(project, slug)).is_some_and(|f| f.unverified.is_some());
                if !passed {
                    let comments = criteria.iter().any(|c| c.comment);
                    self.show_warning(match comments {
                        true => "Not every criterion passed and issue is done yet".into(),
                        false => "Not every criterion passed yet; try them first".into(),
                    });
                } else if fixed {
                    // Fixes landed while it was tried: the stages after
                    // Build go over them again first.
                    self.back_to_verify(project, slug);
                } else {
                    let comments = criteria.iter().filter(|c| c.comment).count();
                    let n = criteria.len() - comments;
                    let mut all = match n {
                        0 => String::new(),
                        1 => "its 1 criterion".to_owned(),
                        n => format!("all {n} criteria"),
                    };
                    if comments > 0 {
                        let done = format!("{} done", plural(comments, "issue"));
                        all = match all.is_empty() {
                            true => done,
                            false => format!("{all}, {done}"),
                        };
                    }
                    let said = format!("passed: {all}");
                    self.tick_feature_said(project, slug, Some(&reading.patch), "you", &said);
                    tracing::info!("manual test of {project}/{slug} passed: {n} criteria");
                }
            }
            Stage::Verify => {
                // Marked by hand, as when no checks are set: AI review
                // starts as on a pass, its last run's findings checked again.
                self.tick_feature(project, slug, Some(&reading.patch), "you");
                let reviewing = self.feature(project, slug).is_some_and(|f| {
                    f.status == Status::Open && f.current() == Some(Stage::AiReview)
                });
                if reviewing {
                    self.launch_stage_agent(project, slug, Stage::AiReview, &[]);
                }
            }
            _ => self.tick_feature(project, slug, Some(&reading.patch), "you"),
        }
        self.probe_feature(project, slug);
    }

    /// Mark the current stage of feature `slug` done by `by` ("you",
    /// "gerdr"), on the code whose patch-id is `patch`, and say so.
    pub(crate) fn tick_feature(
        &mut self,
        project: &str,
        slug: &str,
        patch: Option<&str>,
        by: &str,
    ) {
        let word = if by == "you" { "approved" } else { "done" };
        self.tick_feature_said(project, slug, patch, by, word);
    }

    /// `tick_feature`, the activity's line saying `said` after the stage.
    fn tick_feature_said(
        &mut self,
        project: &str,
        slug: &str,
        patch: Option<&str>,
        by: &str,
        said: &str,
    ) {
        let Some(feature) = self.feature_mut(project, slug) else {
            return;
        };
        let Some(stage) = feature.tick_said(feature::now(), by, patch, said) else {
            return self.show_warning("Nothing left to mark done".into());
        };
        let toast = done_toast(feature, stage);
        self.save_feature(project, slug);
        self.show_success(toast);
        self.feature_cursor_to_current_of(project, slug);
        self.feature_diff_changed(project, slug);
    }
}
