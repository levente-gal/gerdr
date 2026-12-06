//! A shipped feature's retro: an agent of its own reads what gerdr kept of
//! it and proposes, shaped as a brief, what would stop its problems
//! happening to the next feature. Reviewed as a stage's file is; approved,
//! it becomes a new feature with that brief, at Plan.

use super::*;
use crate::{
    feature::{
        filing::Progress,
        proposals,
        watch::{AgentWatch, Look, REST, Seen, Work},
    },
    projects::Retro,
};

/// The retro, in the feature's data folder.
pub(crate) const FILE: &str = "retro.md";
/// The comments it was last sent back with, for its agent.
pub(super) const SENT: &str = "retro-comments.md";
/// What its review says while its agent hasn't written it.
pub(crate) const NONE_YET: &str = "No retro yet: press Retro on the feature's Ship page";
/// Why a retro made into a feature, or filed as issues, can't change.
pub(crate) const MADE: &str = "This retro is a feature or issues already";
/// Why it can't, with none of it left to file: Approve and Send back would
/// only refuse, so its review offers neither.
pub(crate) const ALL_MADE: &str = "All of this retro is a feature or issues already";
/// Why it can't be approved, sent back or edited now: its agent works on it.
pub(crate) const WRITING: &str = "The retro agent is writing it again";
/// How a done feature's retro agent stands, while its tab is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RetroAgent {
    /// No retro agent's tab is there.
    #[default]
    None,
    /// It works: on the retro, or on the comments it was sent back with.
    Writing,
    /// It asks the user something.
    Asks,
    /// Quiet, the retro written since it started: the user's to review.
    Written,
    /// Quiet, with nothing written since it started.
    Stopped,
}

impl RetroAgent {
    /// Whether it works on the retro or asks: nothing starts it again, or
    /// reviews what it writes, then.
    pub(crate) fn busy(self) -> bool {
        matches!(self, RetroAgent::Writing | RetroAgent::Asks)
    }
}

/// How a retro agent stands, as its watch sees it (`look`), its retro
/// written since it started or not (`wrote`). Quiet counts only once it
/// rested for `REST`: herdr can show one idle for a moment between steps.
pub(crate) fn judge(look: &Look, wrote: bool) -> RetroAgent {
    match look.status {
        Some(AgentStatus::Blocked) => RetroAgent::Asks,
        _ if look.working() => RetroAgent::Writing,
        _ if look.rested.is_some_and(|r| r >= REST) && wrote => RetroAgent::Written,
        _ if look.resting() && !wrote && look.since >= Work::Retro.starts() => RetroAgent::Stopped,
        // herdr can't say what it does: its retro unchanged long enough.
        _ if !look.resting() && wrote && look.still >= Work::Retro.quiet() => RetroAgent::Written,
        _ => RetroAgent::Writing,
    }
}

/// What gerdr keeps of a retro agent while it watches it; not saved.
#[derive(Clone, Debug)]
pub(crate) struct RetroWatch {
    agent: AgentWatch,
    /// How it stood when last looked at.
    pub(crate) stands: RetroAgent,
    /// When its retro was written, as last looked at.
    written: Option<u64>,
}

/// `feature`'s retro agent whose tab is there: the newest.
pub(crate) fn live_retro(feature: &Feature) -> Option<&feature::agents::OwnRun> {
    (feature.own_agents.iter().rev())
        .find(|a| a.task.as_deref() == Some("retro") && a.pane.is_some())
}

/// When the retro in feature data dir `data` was last written, in Unix
/// seconds; none while it isn't there.
pub(crate) fn written_at(data: &Path) -> Option<u64> {
    let meta = std::fs::metadata(data.join(FILE))
        .ok()
        .filter(|m| m.is_file())?;
    let at = (meta.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some(at)
}

/// Whether `feature`'s retro was approved: made into a feature or filed,
/// all or some of it.
fn approved(feature: &Feature) -> bool {
    feature.retro_filing().locked()
}

/// Where the retro of `feature` stands, as its review's header says it.
pub(crate) fn state(feature: Option<&Feature>) -> String {
    use crate::feature::filing::{features_named, issues_named};
    match feature {
        Some(f) if !f.retro_filed.is_empty() => {
            format!("filed as {}", issues_named(&f.retro_filed))
        }
        Some(Feature {
            retro_into: Some(slug),
            ..
        }) => format!("made into {}", features_named(slug)),
        _ => "Approve makes its proposals issues or a new feature".into(),
    }
}

/// Where the retro of `feature` stands, its filing gone as far as
/// `progress`: as `state`, saying what Approve still does while some of it
/// is left to file, and that it is being written again while its agent
/// works on it (`writing`) with none of it filed.
pub(crate) fn state_as(
    feature: Option<&Feature>,
    progress: Option<Progress>,
    writing: bool,
) -> String {
    if writing && progress.is_none_or(|p| p == Progress::Open) {
        return "being written again".into();
    }
    let state = state(feature);
    match progress {
        Some(Progress::Partly) => format!("{state} so far: Approve files the rest"),
        _ => state,
    }
}

/// The title of the feature the retro of feature `title` becomes.
fn retro_title(title: &str) -> String {
    format!("Retro: {title}")
}

/// Whether `feature`'s Ship page offers its retro: done, here, not made
/// into a feature yet, and its project's `retro` not off.
pub(super) fn offers_retro(feature: &Feature, ctx: RowCtx) -> bool {
    ctx.retro_offered
        && feature.status == Status::Done
        && feature.writer.is_none()
        && !approved(feature)
}

/// Whether `feature`'s Ship page opens its retro, made into a feature or
/// filed: as [`offers_retro`] would, but approved.
pub(super) fn retro_filed(feature: &Feature, ctx: RowCtx) -> bool {
    ctx.retro_offered
        && feature.status == Status::Done
        && feature.writer.is_none()
        && approved(feature)
}

/// Of `features` (by project), those whose retro became a feature since
/// abandoned: (project, the retro's feature, the abandoned one).
pub(super) fn abandoned_retros(
    features: &BTreeMap<String, Vec<Feature>>,
) -> Vec<(String, String, String)> {
    let gone = |fs: &[Feature], slug: &str| {
        (fs.iter()).any(|f| f.slug == slug && f.status == Status::Abandoned)
    };
    (features.iter())
        .flat_map(|(project, fs)| {
            (fs.iter()).filter_map(move |f| {
                let into = f.retro_into.as_deref().filter(|into| gone(fs, into))?;
                Some((project.clone(), f.slug.clone(), into.to_owned()))
            })
        })
        .collect()
}

impl Gerdr {
    /// Start done feature `slug`'s retro as its page's button asks: its
    /// retro agent still there is closed first, once asked; it waits while
    /// that one works.
    pub(crate) fn ask_retro(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        if live_retro(feature).is_none() {
            return self.retro_with_skills(project, slug);
        }
        if self.engine.retro_agent(feature).busy() {
            return self.show_warning(WRITING.into());
        }
        self.ask_retro_again(project, slug);
    }

    /// Start done feature `slug`'s retro again, as the user said: its quiet
    /// retro agent closes only once the new one starts (`start_retro`), so
    /// cancelling the skills question keeps it.
    pub(crate) fn retro_again(&mut self, project: &str, slug: &str) {
        self.retro_with_skills(project, slug);
    }

    /// Close the tab of feature `slug`'s retro agent, unless it works or
    /// asks: its record forgets it at once, so the page shows it gone.
    pub(crate) fn close_retro_agent(&mut self, project: &str, slug: &str) {
        self.drop_retro_toasts(project, slug);
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        if let Some((n, pane)) = self.engine.quiet_retro(feature) {
            self.close_retro_run(project, slug, n, &pane);
        }
    }

    /// The toasts saying feature `slug`'s retro is ready go: it was dealt
    /// with, or is being written again.
    fn drop_retro_toasts(&mut self, project: &str, slug: &str) {
        self.drop_toast_actions(|a| {
            matches!(a, crate::ui::menu::MenuAction::ReviewDoc(p, s, DocFile::Retro)
                if p == project && s == slug)
        });
    }

    /// Close own agent `n` of feature `slug`, a retro agent in `pane`.
    fn close_retro_run(&mut self, project: &str, slug: &str, n: u32, pane: &str) {
        self.close_herdr_pane(pane);
        let now = feature::now();
        if let Some(f) = self.feature_mut(project, slug)
            && let Some(own) = f.own_agents.iter_mut().find(|a| a.n == n)
        {
            own.pane = None;
            let what = format!("Retro agent's tab closed: {} (agent {n})", own.agent);
            f.log(now, what);
            self.save_feature(project, slug);
        }
    }

    /// Start done feature `slug`'s retro: first asking to install the
    /// skills it works by where they aren't.
    fn retro_with_skills(&mut self, project: &str, slug: &str) {
        let wanted: Vec<String> = (super::project_run::RETRO_SKILLS.iter())
            .map(|n| (*n).to_owned())
            .collect();
        let without = crate::ui::confirm::Then::StartRetro {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        if !self.ask_skills(&wanted, "retro", without) {
            self.start_retro(project, slug, None);
        }
    }

    /// Look at each retro agent of `project` (`judge`), one paused or on a
    /// machine out of reach staying as it was, and tell the user once each
    /// time one has rested with its retro written anew: noted, with a
    /// Review button.
    pub(crate) fn retro_agents_tick(&mut self, project: &str) {
        let Some(all) = self.engine.features.all.get(project) else {
            return;
        };
        let live: Vec<(String, u32, String, u64, Option<u64>)> = (all.iter())
            .filter(|f| f.writer.is_none())
            .filter_map(|f| {
                let own = live_retro(f)?;
                Some((
                    f.slug.clone(),
                    own.n,
                    own.pane.clone()?,
                    own.started,
                    own.written,
                ))
            })
            .collect();
        // A retro agent whose tab is gone has nothing to watch.
        (self.engine.jobs.retros).retain(|(p, slug, n), _| {
            p != project || live.iter().any(|(s, m, ..)| s == slug && m == n)
        });
        let now = Instant::now();
        for (slug, n, pane, started, told) in live {
            if self.pane_out_of_reach(&pane) || self.pane_paused(&pane) {
                continue;
            }
            let (status, alive) = self
                .engine
                .agent_key_state(&crate::agents::AgentKey::Herdr(pane.clone()));
            let written = written_at(&store::dir(None, project, &slug)).filter(|at| *at >= started);
            let watch = (self.engine.jobs.retros)
                .entry((project.to_owned(), slug.clone(), n))
                .or_insert_with(|| RetroWatch {
                    agent: AgentWatch::new(Work::Retro, now),
                    stands: RetroAgent::Writing,
                    written,
                });
            if watch.written != written {
                watch.written = written;
                watch.agent.touched(now);
            }
            let look = watch.agent.look(Seen { status, alive }, now);
            watch.stands = judge(&look, written.is_some());
            let Some(at) = written.filter(|_| watch.stands == RetroAgent::Written) else {
                continue;
            };
            if told.is_some_and(|told| told >= at) {
                continue;
            }
            let now = feature::now();
            let Some(f) = self.feature_mut(project, &slug) else {
                continue;
            };
            let Some(own) = f.own_agents.iter_mut().find(|a| a.n == n) else {
                continue;
            };
            own.written = Some(at);
            f.log(now, "Retro written".to_owned());
            let title = f.title.clone();
            self.save_feature(project, &slug);
            let summary = format!("Retro of \u{201c}{title}\u{201d} is ready for review");
            self.notify_feature(project, &slug, Some(pane), &summary);
            let review = crate::ui::menu::MenuAction::ReviewDoc(
                project.to_owned(),
                slug.clone(),
                DocFile::Retro,
            );
            let button = Some(("Review".into(), review));
            self.toast_with(summary, crate::ui::toast::Level::Warning, button);
        }
    }

    /// Start done feature `slug`'s retro agent, an agent of its own on AI
    /// review's agent CLI, in a tab of its workspace; `sent`: the comments
    /// its last retro was sent back with.
    pub(crate) fn start_retro(&mut self, project: &str, slug: &str, sent: Option<PathBuf>) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return self.show_warning("That feature is gone".into());
        };
        if feature.status != Status::Done {
            let title = &feature.title;
            return self.show_warning(format!("\u{201c}{title}\u{201d} isn't done yet"));
        }
        if approved(&feature) {
            return self.show_warning(MADE.into());
        }
        let (_, command) = match self.engine.picked_cli(&feature, Stage::AiReview) {
            Ok(picked) => picked,
            Err(why) => return self.show_warning(why),
        };
        let data = store::dir(None, project, slug);
        let sent = sent.map(|p| p.display().to_string()).unwrap_or_default();
        let [method, rest @ ..] = super::project_run::RETRO_SKILLS else {
            unreachable!("a retro works by a skill");
        };
        let rest: Vec<String> = rest.iter().map(|n| (*n).to_owned()).collect();
        let home = self.engine.skills_home();
        let skills = feature::skills::found(&home, &rest);
        // Its agents' chats, kept by AI work: where they searched and what
        // their tools cost.
        let chats = (self.ai_work.dir(project, slug))
            .map(|dir| dir.join("sessions"))
            .filter(|dir| dir.is_dir());
        let vars = [
            ("retro.path", data.join(FILE).display().to_string()),
            ("proposal.path", data.join(FILE).display().to_string()),
            ("retro.comments", sent),
            ("skills", feature::skills::listed(&home, &skills)),
            (
                "feature.chats",
                (chats.as_ref()).map_or(String::new(), |d| d.display().to_string()),
            ),
        ];
        let mut vars: crate::features::prompts::render::Vars =
            vars.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        let method = feature::skills::method(&home, method);
        let skill_dir = (!method.is_empty() || !skills.is_empty()).then(|| home.clone());
        vars.extend(method);
        let task = crate::features::stages::agents::OwnTask {
            template: "retro",
            dirs: chats.into_iter().chain(skill_dir).collect(),
            vars,
            called: "Retro agent",
            picked: "AI review agent",
        };
        let Some((w, _)) = self.ensure_feature_workspace(project, slug) else {
            return;
        };
        // One retro agent at a time: a quiet one gives way to the new one,
        // closed after it starts: herdr ends a workspace with its last tab.
        let old = self.engine.quiet_retro(&feature);
        self.drop_retro_toasts(project, slug);
        self.start_own_agent(w, project, slug, &command, Some(task));
        if let Some((n, pane)) = old {
            self.close_retro_run(project, slug, n, &pane);
        }
    }

    /// Make feature `slug`'s approved retro a new feature: its proposals
    /// merged into the brief.
    pub(crate) fn retro_feature(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return self.show_warning("That feature is gone".into());
        };
        if approved(&feature) {
            return self.show_warning(MADE.into());
        }
        let path = store::dir(None, project, slug).join(FILE);
        let Some(found) = self.proposals_read(&feature.retro_origin(), &path) else {
            return;
        };
        if let Err(lacks) =
            feature::artifacts::check(Stage::Discover, &proposals::brief(&found, slug))
        {
            return self.show_warning(format!(
                "The retro can't be a brief yet: {}",
                lacks.join(", ")
            ));
        }
        let Some(p) = self.engine.projects.project(project) else {
            return self.show_warning("gerdr has no such project".into());
        };
        let search = texts::root_search(p);
        let others = self.other_projects_dirs(project);
        let named = |of: Option<&str>| -> Vec<String> {
            (feature.touched())
                .filter(|r| r.project.as_deref() == of)
                .map(|r| r.name.clone())
                .collect()
        };
        let home = named(None);
        // Each linked project the feature touched comes along, found as the
        // new feature dialog finds it.
        let mut linked = Vec::new();
        for link in &feature.links {
            let touched = named(Some(&link.project));
            let Some(lp) = self.engine.projects.project(&link.project) else {
                continue;
            };
            if touched.is_empty() {
                continue;
            }
            let (search, others) = (
                texts::root_search(lp),
                self.other_projects_dirs(&link.project),
            );
            linked.push((
                link.project.clone(),
                lp.name.clone(),
                link.root.clone(),
                search,
                others,
                touched,
            ));
        }
        let title = retro_title(&feature.title);
        let new = self.new_feature_slug(project, &title);
        if self.starting(project, &new).is_some() {
            return self.show_warning(format!("\u{201c}{title}\u{201d} is being made already"));
        }
        self.doc_done(project, slug, DocFile::Retro);
        let busy = Busy {
            project: project.to_owned(),
            slug: new.clone(),
            job: Job::Create,
            repo: None,
            what: format!("Creating \u{201c}{title}\u{201d}"),
        };
        let then = starting::Then::Retro(slug.to_owned());
        let (from, project) = (feature.root.clone(), project.to_owned());
        let shown = title.clone();
        let work =
            std::sync::Arc::new(move || {
                let (from, project, title, new) =
                    (from.clone(), project.clone(), title.clone(), new.clone());
                let links = linked.clone().into_iter().map(
                    |(project, name, root, search, others, named)| {
                        let (root, touched) =
                            phone_page::link_root(&root, &search, &others, &named)
                                .map_err(|why| format!("{name}: {why}"))?;
                        Ok(layout::LinkSpec {
                            project,
                            name,
                            root,
                            touched,
                        })
                    },
                );
                let links: Result<Vec<_>, String> = links.collect();
                let made = phone_page::phone_root(&from, &search, &others, &home)
                    .and_then(|(root, touched)| Ok((root, touched, links?)));
                let (root, result) = match made {
                    Ok((root, touched, links)) => {
                        let result = layout::create_spanning(&root, &new, &touched, &links);
                        (root, result)
                    }
                    Err(why) => {
                        let root = layout::Root {
                            path: from,
                            multi: false,
                            repos: Vec::new(),
                            home: None,
                        };
                        (root, Err(why))
                    }
                };
                Done::Created {
                    project,
                    title,
                    slug: new,
                    root,
                    result,
                }
            });
        self.start_making(busy, &shown, then, true, work);
    }

    /// The worktrees of the feature feature `from`'s retro becomes were
    /// made, or not: kept as any new feature is, its brief the retro,
    /// Discover approved.
    pub(super) fn retro_created(
        &mut self,
        from: String,
        project: String,
        title: String,
        slug: String,
        root: layout::Root,
        result: Result<(layout::Created, Vec<(feature::Link, layout::Created)>), String>,
    ) {
        self.feature_created(project.clone(), title.clone(), slug.clone(), root, result);
        if self.feature(&project, &slug).is_none() {
            return;
        }
        let (old, new) = (
            store::dir(None, &project, &from),
            store::dir(None, &project, &slug),
        );
        let Some(brief) = feature::artifacts::path(&new, Stage::Discover) else {
            return;
        };
        let merged = std::fs::read_to_string(old.join(FILE)).map(|text| {
            proposals::parse(&text).map_or(text, |found| proposals::brief(&found, &from))
        });
        let copied = merged.and_then(|text| crate::projects::write_atomic(&brief, text.as_bytes()));
        if let Err(err) = copied {
            tracing::warn!("writing {}: {err}", brief.display());
            return self.show_error(format!(
                "Couldn't give \u{201c}{title}\u{201d} the retro as its brief: {err}"
            ));
        }
        let now = feature::now();
        if let Some(f) = self.feature_mut(&project, &from) {
            let mut filing = f.retro_filing();
            filing.made_into(&slug);
            f.keep_retro_filing(&filing);
            f.log(now, format!("Retro approved: it is feature {slug}"));
            self.save_feature(&project, &from);
            // Its work is done: its tab goes, unless it still works.
            self.close_retro_agent(&project, &from);
        }
        if let Some(f) = self.feature_mut(&project, &slug) {
            f.log(now, format!("Made from the retro of feature {from}"));
            f.skills = super::project_run::RunKind::Retro.kept();
            self.save_feature(&project, &slug);
        }
        self.approve_stage(&project, &slug, Stage::Discover);
    }

    /// Type `line` into own agent pane `pane` while an agent still runs
    /// there: one back at its shell's prompt would run it as a command.
    pub(super) fn tell_own_agent(
        &mut self,
        pane: &str,
        line: &str,
        then: crate::chat::LineFor,
    ) -> Result<(), String> {
        if !self.pane_there(pane) || crate::machines::work::split_pane(pane).is_some() {
            return Err(crate::features::stages::build::TAB_GONE.into());
        }
        let Some(herdr) = self.session.herdr.as_mut() else {
            return Err("herdr isn't connected".into());
        };
        if crate::panes::prepare::step(&herdr.process_info(pane))
            != crate::panes::prepare::Step::Busy
        {
            return Err(crate::features::stages::build::AGENT_QUIT.into());
        }
        self.type_to_agent(pane, line, then)
    }
}

impl crate::flow::engine::Engine {
    /// Give back the retros made into a feature since abandoned: Approve
    /// makes their proposals a feature or issues again. Restoring that
    /// feature leaves the retro open.
    pub(crate) fn free_abandoned_retros(&mut self) {
        let now = feature::now();
        for (project, slug, into) in abandoned_retros(&self.features.all) {
            if let Some(f) = self.feature_mut(&project, &slug) {
                f.retro_into = None;
                f.log(
                    now,
                    format!("Retro open again: feature {into} was abandoned"),
                );
            }
            self.save_feature(&project, &slug);
        }
    }

    /// When `feature`'s retro runs, by its project's `retro`.
    pub(crate) fn retro_setting(&self, feature: &Feature) -> Retro {
        self.projects.workflows(feature, |w| w.retro).home
    }

    /// How `feature`'s retro agent stands, as its watch last judged it
    /// (`retro_agents_tick`); writing while it wasn't looked at yet.
    pub(crate) fn retro_agent(&self, feature: &Feature) -> RetroAgent {
        let Some(own) = live_retro(feature) else {
            return RetroAgent::None;
        };
        let key = (feature.project.clone(), feature.slug.clone(), own.n);
        (self.jobs.retros.get(&key)).map_or(RetroAgent::Writing, |w| w.stands)
    }

    /// Whether shipped feature `slug`'s retro starts as it ships: its
    /// project asks for that (`Retro::Auto`) and it did ship.
    pub(super) fn retro_due(&self, project: &str, slug: &str) -> bool {
        let Some(feature) = self.feature(project, slug) else {
            return false;
        };
        let unshipped = (feature.marks.get(&Stage::Ship))
            .is_some_and(|m| m.note == super::ship_page::FINISHED_UNSHIPPED);
        !unshipped && self.retro_setting(feature) == Retro::Auto
    }
}

impl crate::flow::engine::Engine {
    /// The number and pane of `feature`'s retro agent, when it neither
    /// works nor asks.
    fn quiet_retro(&self, feature: &Feature) -> Option<(u32, String)> {
        let own = live_retro(feature)?;
        let pane = own.pane.clone()?;
        (!self.retro_agent(feature).busy()).then_some((own.n, pane))
    }

    /// Whether `pane` is a retro agent's whose retro waits on the user, as
    /// its card says: the sidebar's row, "Needs you" and its tab say so too.
    pub(crate) fn retro_turn_at(&self, pane: &str) -> bool {
        (self.features.all.values().flatten()).any(|f| {
            live_retro(f).is_some_and(|a| a.pane.as_deref() == Some(pane))
                && self.retro_agent(f) == RetroAgent::Written
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::tests::{feature, repo};

    #[test]
    fn a_retro_whose_feature_was_abandoned_is_given_back() {
        let mut from = feature("shipped", vec![repo("api", true)], 0);
        from.retro_into = Some("retro-shipped".into());
        let mut into = feature("retro-shipped", vec![repo("api", true)], 0);
        let mut other = feature("other", vec![repo("api", true)], 0);
        other.retro_into = Some("kept".into());
        let kept = feature("kept", vec![repo("api", true)], 0);
        let mut all = BTreeMap::from([("p".to_owned(), vec![from, into.clone(), other, kept])]);
        // Still open: the retro stays made.
        assert_eq!(abandoned_retros(&all), Vec::new());
        into.status = Status::Abandoned;
        all.get_mut("p").unwrap()[1] = into;
        assert_eq!(
            abandoned_retros(&all),
            [("p".into(), "shipped".into(), "retro-shipped".into())]
        );
    }
}

#[cfg(test)]
mod watch_tests {
    use std::time::{Duration, Instant};

    use super::{RetroAgent, judge};
    use crate::{
        feature::watch::{AgentWatch, Seen, Work},
        panes::herdr::AgentStatus,
    };

    fn seen(status: AgentStatus) -> Seen {
        Seen {
            status: Some(status),
            alive: true,
        }
    }

    fn at(t0: Instant, secs: u64) -> Instant {
        t0 + Duration::from_secs(secs)
    }

    #[test]
    fn a_retro_is_written_only_once_its_agent_rested() {
        let t0 = Instant::now();
        let mut w = AgentWatch::new(Work::Retro, t0);
        let mut stands = |s: Seen, secs, wrote| judge(&w.look(s, at(t0, secs)), wrote);
        assert_eq!(
            stands(seen(AgentStatus::Working), 1, false),
            RetroAgent::Writing
        );
        // Idle a moment between two steps, its retro already there.
        assert_eq!(
            stands(seen(AgentStatus::Idle), 60, true),
            RetroAgent::Writing
        );
        assert_eq!(
            stands(seen(AgentStatus::Working), 61, true),
            RetroAgent::Writing
        );
        assert_eq!(
            stands(seen(AgentStatus::Done), 70, true),
            RetroAgent::Writing
        );
        assert_eq!(
            stands(seen(AgentStatus::Done), 100, true),
            RetroAgent::Written
        );
        assert_eq!(
            stands(seen(AgentStatus::Blocked), 101, true),
            RetroAgent::Asks
        );
    }

    #[test]
    fn quiet_with_nothing_written_it_stopped_once_past_its_start() {
        let t0 = Instant::now();
        let mut w = AgentWatch::new(Work::Retro, t0);
        assert_eq!(
            judge(&w.look(seen(AgentStatus::Idle), at(t0, 10)), false),
            RetroAgent::Writing
        );
        assert_eq!(
            judge(&w.look(seen(AgentStatus::Idle), at(t0, 30)), false),
            RetroAgent::Stopped
        );
    }

    #[test]
    fn with_no_status_its_retro_unchanged_long_enough_is_written() {
        let t0 = Instant::now();
        let mut w = AgentWatch::new(Work::Retro, t0);
        let unknown = Seen {
            status: None,
            alive: true,
        };
        w.touched(at(t0, 5));
        assert_eq!(
            judge(&w.look(unknown, at(t0, 300)), true),
            RetroAgent::Writing
        );
        assert_eq!(
            judge(&w.look(unknown, at(t0, 605)), true),
            RetroAgent::Written
        );
        assert_eq!(
            judge(&w.look(unknown, at(t0, 605)), false),
            RetroAgent::Writing
        );
        let unknown = seen(AgentStatus::Unknown);
        assert_eq!(
            judge(&w.look(unknown, at(t0, 606)), true),
            RetroAgent::Written
        );
    }
}
