//! A shipped feature's retro: an agent of its own reads what gerdr kept of
//! it and proposes, shaped as a brief, what would stop its problems
//! happening to the next feature. Reviewed as a stage's file is; approved,
//! it becomes a new feature with that brief, at Plan.

use super::*;
use crate::{
    feature::proposals::{self, Proposal},
    projects::Retro,
};

/// The retro, in the feature's data folder.
pub(crate) const FILE: &str = "retro.md";
/// The comments it was last sent back with, for its agent.
const SENT: &str = "retro-comments.md";
/// What its review says while its agent hasn't written it.
pub(crate) const NONE_YET: &str = "No retro yet: press Retro on the feature's Ship page";
/// Why a retro made into a feature, or filed as issues, can't change.
const MADE: &str = "This retro is a feature or issues already";

/// Whether `feature`'s retro was approved: made into a feature or filed,
/// all or some of it.
fn approved(feature: &Feature) -> bool {
    feature.retro_into.is_some() || !feature.retro_filed.is_empty()
}

/// Where the retro of `feature` stands, as its review's header says it.
pub(crate) fn state(feature: Option<&Feature>) -> String {
    match feature {
        Some(f) if !f.retro_filed.is_empty() => {
            format!("filed as issues {}", f.retro_filed.join(", "))
        }
        Some(Feature {
            retro_into: Some(slug),
            ..
        }) => format!("made into feature {slug}"),
        _ => "Approve makes its proposals issues or a new feature".into(),
    }
}

/// Why the retro of `feature` can't be edited now. None: it can.
pub(crate) fn locked(feature: Option<&Feature>) -> Option<&'static str> {
    feature.filter(|f| approved(f)).map(|_| MADE)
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

impl Gerdr {
    /// When `feature`'s retro runs, by its project's `retro`.
    pub(crate) fn retro_setting(&self, feature: &Feature) -> Retro {
        self.projects.workflows(feature, |w| w.retro).home
    }

    /// Start done feature `slug`'s retro as its page's button asks: first
    /// asking to install the skills it works by where they aren't.
    pub(crate) fn ask_retro(&mut self, project: &str, slug: &str) {
        let feature = self.feature(project, slug).cloned();
        let picked = (feature.as_ref()).and_then(|f| self.picked_cli(f, Stage::AiReview).ok());
        if let (Some(feature), Some((_, command))) = (feature, picked) {
            let agent = crate::integrations::by_command(&command);
            let wanted: Vec<String> = (super::project_run::RETRO_SKILLS.iter())
                .map(|n| (*n).to_owned())
                .collect();
            let without = crate::confirm::Then::StartRetro {
                project: project.to_owned(),
                slug: slug.to_owned(),
            };
            if self.ask_skills(agent, &feature.dir, &wanted, "retro", without) {
                return;
            }
        }
        self.start_retro(project, slug, None);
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
        let (_, command) = match self.picked_cli(&feature, Stage::AiReview) {
            Ok(picked) => picked,
            Err(why) => return self.show_warning(why),
        };
        let data = store::dir(None, project, slug);
        let sent = sent.map(|p| p.display().to_string()).unwrap_or_default();
        let agent = crate::integrations::by_command(&command);
        let [method, rest @ ..] = super::project_run::RETRO_SKILLS else {
            unreachable!("a retro works by a skill");
        };
        let rest: Vec<String> = rest.iter().map(|n| (*n).to_owned()).collect();
        let skills = feature::skills::installed_for(agent, &feature.dir, &rest);
        // Its agents' chats, kept by AI work: where they searched and what
        // their tools cost.
        let chats = (self.ai_work.dir(project, slug))
            .map(|dir| dir.join("sessions"))
            .filter(|dir| dir.is_dir());
        let vars = [
            ("retro.path", data.join(FILE).display().to_string()),
            ("proposal.path", data.join(FILE).display().to_string()),
            ("retro.comments", sent),
            ("skills", feature::skills::listed(&skills)),
            (
                "feature.chats",
                (chats.as_ref()).map_or(String::new(), |d| d.display().to_string()),
            ),
        ];
        let mut vars: crate::prompts::render::Vars =
            vars.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        let (method, skill_dir) = feature::skills::method(agent, &feature.dir, method);
        vars.extend(method);
        let task = crate::feature_agents::OwnTask {
            template: "retro",
            dirs: chats.into_iter().chain(skill_dir).collect(),
            vars,
            called: "Retro agent",
            picked: "AI review agent",
        };
        let Some((w, _)) = self.ensure_feature_workspace(project, slug) else {
            return;
        };
        self.start_own_agent(w, project, slug, &command, Some(task));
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

    /// Feature `slug`'s retro is approved: a new feature of the same
    /// repositories, its linked projects' too, is made off the thread, the
    /// retro its brief (`retro_created`), and the review closes.
    pub(crate) fn approve_retro(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return self.show_warning("That feature is gone".into());
        };
        if feature.retro_into.is_some() {
            return self.show_warning(MADE.into());
        }
        let Some(proposals) = self.retro_proposals(project, slug) else {
            return;
        };
        // Some filed before one failed: the rest are filed, the rest only.
        match proposals::unfiled(feature.retro_filed.len(), proposals.len()) {
            None => return self.show_warning(MADE.into()),
            Some(true) => return self.file_retro(project, slug),
            Some(false) => {}
        }
        let team = match crate::team::read(&feature.root) {
            Ok(team) => team,
            Err(why) => return self.show_warning(why),
        };
        let Some(team) = team else {
            return self.retro_feature(project, slug);
        };
        let n = proposals.len();
        let issues = proposals::issues(n);
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.ask_or(
            format!("File {issues} for the team?"),
            format!(
                "Each proposal becomes an issue labelled {}, for any teammate to start. \
                 Make feature makes them one feature here instead.",
                team.ready_label
            ),
            Some((
                "Make feature",
                crate::confirm::Then::RetroFeature {
                    project: project.clone(),
                    slug: slug.clone(),
                },
            )),
            "File issues",
            crate::confirm::Then::FileRetro { project, slug },
        );
    }

    /// The proposals of feature `slug`'s retro, or `None`, said why.
    fn retro_proposals(&mut self, project: &str, slug: &str) -> Option<Vec<Proposal>> {
        let data = store::dir(None, project, slug);
        let Ok(text) = std::fs::read_to_string(data.join(FILE)) else {
            self.show_warning(NONE_YET.into());
            return None;
        };
        match proposals::parse(&text) {
            Ok(found) => Some(found),
            Err(lacks) => {
                let lacks = lacks.join(", ");
                self.show_warning(format!("The retro's proposals aren't whole yet: {lacks}"));
                None
            }
        }
    }

    /// File feature `slug`'s retro's proposals on the team's tracker, one
    /// issue each, off the thread.
    pub(crate) fn file_retro(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return self.show_warning("That feature is gone".into());
        };
        let Some(mut proposals) = self.retro_proposals(project, slug) else {
            return;
        };
        // Those filed already, before one failed, aren't filed again.
        proposals.drain(..feature.retro_filed.len().min(proposals.len()));
        let linear = self.inbox.linear.clone();
        let footer = format!(
            "From the retro of feature \u{201c}{}\u{201d} (gerdr).",
            feature.title
        );
        let (p, s) = (project.to_owned(), slug.to_owned());
        self.toast(
            format!(
                "Filing {} for the team\u{2026}",
                proposals::issues(proposals.len())
            ),
            crate::toast::Level::Info,
        );
        self.feature_work(None, move |_| {
            let (filed, failed) =
                file_proposals(&feature.root, linear.as_ref(), &proposals, &footer);
            Done::RetroFiled {
                project: p,
                slug: s,
                filed,
                failed,
            }
        });
    }

    /// Feature `slug`'s retro's proposals were filed, all or up to the one
    /// that failed: kept, after those filed before, said, and its review
    /// closed once all went.
    pub(super) fn retro_filed(
        &mut self,
        project: &str,
        slug: &str,
        filed: Vec<crate::tracker::Filed>,
        failed: Option<String>,
    ) {
        let keys: Vec<String> = filed.iter().map(|f| f.key.clone()).collect();
        if let Some(f) = self.feature_mut(project, slug) {
            let now = feature::now();
            for one in &filed {
                f.log(
                    now,
                    format!("Retro proposal filed as {} ({})", one.key, one.url),
                );
            }
            f.retro_filed.extend(keys.iter().cloned());
            self.save_feature(project, slug);
        }
        match failed {
            None => {
                self.doc_done(project, slug, DocFile::Retro);
                self.toast(
                    format!("Filed {} for the team", keys.join(", ")),
                    crate::toast::Level::Success,
                );
            }
            Some(why) if keys.is_empty() => {
                self.show_warning(format!("Couldn't file the retro's proposals: {why}"))
            }
            Some(why) => self.show_warning(format!(
                "Filed {}, then couldn't file the rest: {why}. Approve files the rest",
                keys.join(", ")
            )),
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
        let Some(found) = self.retro_proposals(project, slug) else {
            return;
        };
        if let Err(lacks) = feature::artifacts::check(Stage::Discover, &proposals::brief(&found)) {
            return self.show_warning(format!(
                "The retro can't be a brief yet: {}",
                lacks.join(", ")
            ));
        }
        let Some(p) = self.projects.project(project) else {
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
            let Some(lp) = self.projects.project(&link.project) else {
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
        let key = (project.to_owned(), new.clone());
        if self.features.retro_new.contains_key(&key) {
            return self.show_warning(format!("\u{201c}{title}\u{201d} is being made already"));
        }
        self.features.retro_new.insert(key, slug.to_owned());
        self.doc_done(project, slug, DocFile::Retro);
        let busy = Busy {
            project: project.to_owned(),
            slug: new.clone(),
            job: Job::Create,
            repo: None,
            what: format!("Creating \u{201c}{title}\u{201d}"),
        };
        let (from, project) = (feature.root.clone(), project.to_owned());
        self.feature_work(Some(busy), move |_| {
            let links = linked
                .into_iter()
                .map(|(project, name, root, search, others, named)| {
                    let (root, touched) = phone_page::link_root(&root, &search, &others, &named)
                        .map_err(|why| format!("{name}: {why}"))?;
                    Ok(layout::LinkSpec {
                        project,
                        name,
                        root,
                        touched,
                    })
                });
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
        let merged = std::fs::read_to_string(old.join(FILE))
            .map(|text| proposals::parse(&text).map_or(text, |found| proposals::brief(&found)));
        let copied = merged.and_then(|text| crate::projects::write_atomic(&brief, text.as_bytes()));
        if let Err(err) = copied {
            tracing::warn!("writing {}: {err}", brief.display());
            return self.show_error(format!(
                "Couldn't give \u{201c}{title}\u{201d} the retro as its brief: {err}"
            ));
        }
        let now = feature::now();
        if let Some(f) = self.feature_mut(&project, &from) {
            f.retro_into = Some(slug.clone());
            f.log(now, format!("Retro approved: it is feature {slug}"));
            self.save_feature(&project, &from);
        }
        if let Some(f) = self.feature_mut(&project, &slug) {
            f.log(now, format!("Made from the retro of feature {from}"));
            self.save_feature(&project, &slug);
        }
        self.approve_stage(&project, &slug, Stage::Discover);
    }

    /// Send feature `slug`'s retro back with `comments` (Markdown), kept
    /// beside it: pasted into its retro agent while that still runs, as a
    /// stage's file goes back, else a new retro agent writes it again.
    pub(crate) fn send_back_retro(&mut self, project: &str, slug: &str, comments: String) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return self.show_warning("That feature is gone".into());
        };
        if approved(&feature) {
            return self.show_warning(MADE.into());
        }
        let data = store::dir(None, project, slug);
        let sent = data.join(SENT);
        if let Err(err) = crate::projects::write_atomic(&sent, comments.as_bytes()) {
            tracing::warn!("writing {}: {err}", sent.display());
            return self.show_error(format!("Couldn't keep the comments: {err}"));
        }
        let last = (feature.own_agents.iter().rev())
            .find(|a| a.task.as_deref() == Some("retro"))
            .and_then(|a| Some((a.n, a.agent.clone(), a.pane.clone()?)));
        let told = last.and_then(|(n, agent, pane)| {
            let values = [
                ("artifact.path", data.join(FILE).display().to_string()),
                ("comments.path", sent.display().to_string()),
            ];
            let values = values.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            let line = crate::prompts::render_builtin("send-back", &values).ok()?;
            // Said once typed: typing can still fail.
            let then = crate::chat::LineFor::Said {
                log: Some((project.to_owned(), slug.to_owned())),
                done: format!("Retro sent back: {agent} (agent {n})"),
                failed: format!("Retro couldn't be sent back to {agent} (agent {n})"),
                success: Some(format!("Sent the retro back to {agent}")),
                doc: Some(DocFile::Retro),
            };
            self.tell_own_agent(&pane, line.trim(), then).ok()
        });
        // A new retro agent writes it again, from the comments kept.
        if told.is_none() {
            self.doc_done(project, slug, DocFile::Retro);
            self.start_retro(project, slug, Some(sent));
        }
    }

    /// Type `line` into own agent pane `pane` while an agent still runs
    /// there: one back at its shell's prompt would run it as a command.
    pub(super) fn tell_own_agent(
        &mut self,
        pane: &str,
        line: &str,
        then: crate::chat::LineFor,
    ) -> Result<(), String> {
        if !self.pane_there(pane) || crate::machine_work::split_pane(pane).is_some() {
            return Err(crate::feature_build::TAB_GONE.into());
        }
        let Some(herdr) = self.session.herdr.as_mut() else {
            return Err("herdr isn't connected".into());
        };
        if crate::prepare::step(&herdr.process_info(pane)) != crate::prepare::Step::Busy {
            return Err(crate::feature_build::AGENT_QUIT.into());
        }
        self.type_to_agent(pane, line, then)
    }
}

/// File each of `proposals` as an issue on the tracker of the team of
/// project home `home`, its body ending with `footer`: those filed, and
/// why it stopped if it did: its caller keeps those filed and passes only
/// the rest when asked again. Blocks.
pub(crate) fn file_proposals(
    home: &Path,
    linear: Option<&crate::config::Linear>,
    proposals: &[Proposal],
    footer: &str,
) -> (Vec<crate::tracker::Filed>, Option<String>) {
    let team = match crate::team::read(home) {
        Ok(Some(team)) => team,
        Ok(None) => return (Vec::new(), Some("the project has no team settings".into())),
        Err(why) => return (Vec::new(), Some(why)),
    };
    let conn = crate::tracker::Conn {
        tracker: &team.tracker,
        root: home,
        linear,
    };
    let mut filed = Vec::new();
    for p in proposals {
        let body = p.issue_body(footer);
        match conn.file(&p.title, &body, &[team.ready_label.as_str()], false) {
            Ok(one) => filed.push(one),
            Err(why) => return (filed, Some(why)),
        }
    }
    (filed, None)
}
