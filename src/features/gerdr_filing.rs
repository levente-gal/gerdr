//! The shell's steps of a retro's or a project run's proposals approved,
//! filed and sent back, the same for both (`feature::filing` decides). Each
//! kind's own: where it keeps them, its agent, and making a feature.

use super::*;
use crate::feature::{
    filing::{self, Approve, Filing, Origin, Went},
    proposals::Proposal,
};

/// What the steps read of a retro or a run, gathered once.
struct Of {
    filing: Filing,
    /// The folder its team settings are read from.
    home: PathBuf,
    /// Its proposals.
    path: PathBuf,
    /// The comments it was last sent back with, for its agent.
    sent: PathBuf,
    /// Its review: project, slug, file.
    doc: (String, String, DocFile),
    /// The run, for a run's umbrella issue and agent.
    run: Option<project_run::Run>,
}

/// How a toast says the proposals couldn't be read, before why.
const UNREAD: &str = "Couldn't read the proposals";

impl Gerdr {
    /// The origin of the proposals under review in file `file` of feature
    /// `slug`, or `None`, said why.
    pub(crate) fn proposals_origin(
        &mut self,
        project: &str,
        slug: &str,
        file: DocFile,
    ) -> Option<Origin> {
        let origin = match file {
            DocFile::Proposal(id) => project_run::load(id).map(|r| r.origin()),
            _ => self.feature(project, slug).map(Feature::retro_origin),
        };
        if origin.is_none() {
            let gone = match file {
                DocFile::Proposal(_) => "That run is gone",
                _ => "That feature is gone",
            };
            self.show_warning(gone.into());
        }
        origin
    }

    /// What the steps read of `origin`'s proposals, `None` once its feature
    /// or run is gone.
    fn proposals_of(&self, origin: &Origin) -> Option<Of> {
        match origin {
            Origin::Retro { project, slug, .. } => {
                let f = self.feature(project, slug)?;
                let data = store::dir(None, project, slug);
                Some(Of {
                    filing: f.retro_filing(),
                    home: crate::projects::home::team_dir(&f.root),
                    path: data.join(retro::FILE),
                    sent: data.join(retro::SENT),
                    doc: (project.clone(), slug.clone(), DocFile::Retro),
                    run: None,
                })
            }
            Origin::Run { id, .. } => {
                let run = project_run::load(*id)?;
                Some(Of {
                    filing: run.filing(),
                    home: run.home.clone(),
                    path: project_run::path(*id),
                    sent: project_run::dir(*id).join(project_run::SENT),
                    doc: (run.project.clone(), String::new(), DocFile::Proposal(*id)),
                    run: Some(run),
                })
            }
        }
    }

    /// Approve `origin`'s proposals: filed for the team or made a feature,
    /// as the user picks, without a team made a feature; those left filed
    /// when some were before one failed.
    pub(crate) fn approve_proposals(&mut self, origin: Origin) {
        let Some(of) = self.proposals_of(&origin) else {
            return self.show_warning(origin.gone().into());
        };
        let Some(found) = self.proposals_read(&origin, &of.path) else {
            return;
        };
        let open = of.filing.open(found).len();
        match of.filing.approve(&origin, open) {
            Approve::Done => return self.show_warning(origin.all_made().into()),
            Approve::Resume => return self.file_proposals(origin),
            Approve::Ask => {}
        }
        let make = match &origin {
            Origin::Retro { project, slug, .. } => crate::ui::confirm::Then::RetroFeature {
                project: project.clone(),
                slug: slug.clone(),
            },
            Origin::Run { id, .. } => crate::ui::confirm::Then::RunFeature(*id),
        };
        let team = match crate::projects::team::read(&of.home) {
            Ok(Some(team)) => team,
            Ok(None) => return self.make_feature(&origin),
            Err(why) => return self.show_warning(why),
        };
        let (title, body) = origin.ask(open, &team.ready_label);
        // Nothing proposed: a run's umbrella alone says what it read.
        let (other, go) = match open {
            0 => (None, "File umbrella"),
            _ => (Some(("Make feature", make)), "File issues"),
        };
        let then = crate::ui::confirm::Then::FileProposals(origin);
        self.ask_or(title, body, other, go, then);
    }

    /// Make `origin`'s proposals a feature, each kind its own way.
    fn make_feature(&mut self, origin: &Origin) {
        match origin {
            Origin::Retro { project, slug, .. } => {
                self.flow_act::<()>(project, slug, crate::flow::Act::RetroFeature)
            }
            Origin::Run { id, .. } => self.run_feature(*id),
        }
    }

    /// File `origin`'s proposals for the team, those not filed yet, then its
    /// umbrella issue, if it has one, assigned to me, off the thread.
    pub(crate) fn file_proposals(&mut self, origin: Origin) {
        let Some(of) = self.proposals_of(&origin) else {
            return self.show_warning(origin.gone().into());
        };
        let Some(found) = self.proposals_read(&origin, &of.path) else {
            return;
        };
        if of
            .filing
            .approve(&origin, of.filing.open(found.clone()).len())
            == Approve::Done
        {
            return self.show_warning(origin.all_made().into());
        }
        let what = filing::filing_what(&of.filing, &origin, &found);
        self.toast(
            format!("Filing {what} for the team\u{2026}"),
            crate::ui::toast::Level::Info,
        );
        let linear = self.inbox.linear.clone();
        let Of {
            filing: before,
            home,
            run,
            ..
        } = of;
        self.feature_work(None, move |_| {
            let went = file_on_tracker(&origin, &before, &found, &home, linear.as_ref(), run);
            Done::ProposalsFiled { origin, went }
        });
    }

    /// `origin`'s proposals were filed, all or up to the one that failed:
    /// kept after those filed before, said, and its review closed once all
    /// went.
    pub(super) fn proposals_filed(&mut self, origin: Origin, went: Went) {
        let Some(Of {
            mut filing, doc, ..
        }) = self.proposals_of(&origin)
        else {
            return;
        };
        filing.went(&went);
        match &origin {
            Origin::Retro { project, slug, .. } => {
                let act = crate::flow::Act::RetroFiled {
                    filing: filing.clone(),
                    filed: went.filed.clone(),
                };
                self.flow_act::<()>(project, slug, act);
            }
            Origin::Run { kind, id } => {
                if let Some(mut run) = project_run::load(*id) {
                    run.keep_filing(&filing);
                    if let Err(why) = project_run::save(&run) {
                        self.show_error(why);
                    }
                }
                // The review just filed isn't due any more.
                if filing.umbrella.is_some() && *kind == project_run::RunKind::Architecture {
                    self.inbox.issues.last.due = None;
                }
            }
        }
        match filing.said(&origin, went.failed.as_deref()) {
            Ok(text) => {
                self.doc_done(&doc.0, &doc.1, doc.2);
                self.toast(text, crate::ui::toast::Level::Success);
            }
            Err(text) => self.show_warning(text),
        }
    }

    /// Send `origin`'s proposals back with `comments` (Markdown), kept
    /// beside them: pasted into its agent while that still runs, as a
    /// stage's file goes back, else a new agent writes them again. Refused
    /// once one was filed or made a feature.
    pub(crate) fn send_back_proposals(&mut self, origin: Origin, comments: String) {
        let Some(of) = self.proposals_of(&origin) else {
            return self.show_warning(origin.gone().into());
        };
        if of.filing.kept() {
            return self.show_warning(origin.made().into());
        }
        if let Err(err) = crate::projects::write_atomic(&of.sent, comments.as_bytes()) {
            tracing::warn!("writing {}: {err}", of.sent.display());
            return self.show_error(format!("Couldn't keep the comments: {err}"));
        }
        let told = self.proposals_agent(&origin, &of).and_then(|(pane, then)| {
            let values = [
                ("artifact.path", of.path.display().to_string()),
                ("comments.path", of.sent.display().to_string()),
            ];
            let values = values.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
            let line = crate::features::prompts::render_builtin("send-back", &values).ok()?;
            let project = match &origin {
                Origin::Retro { project, .. } => project.clone(),
                Origin::Run { .. } => self.project.clone().unwrap_or_default(),
            };
            self.tell_own_agent(&project, &pane, line.trim(), then).ok()
        });
        if told.is_some() {
            return;
        }
        // A new agent writes them again, from the comments kept.
        let (project, slug, file) = &of.doc;
        self.doc_done(project, slug, *file);
        match (origin, of.run) {
            (Origin::Retro { project, slug, .. }, _) => self.flow_act::<()>(
                &project,
                &slug,
                crate::flow::Act::StartRetro {
                    sent: Some(of.sent),
                },
            ),
            (Origin::Run { .. }, Some(run)) => self.start_run_agent(run, Some(of.sent)),
            (Origin::Run { .. }, None) => {}
        }
    }

    /// The pane of the agent that wrote `origin`'s proposals, and what is
    /// said as a line goes to it.
    fn proposals_agent(&self, origin: &Origin, of: &Of) -> Option<(String, crate::chat::LineFor)> {
        match origin {
            Origin::Retro { project, slug, .. } => {
                let f = self.feature(project, slug)?;
                let (n, agent, pane) = super::retro::live_retro(f)
                    .and_then(|a| Some((a.n, a.agent.clone(), a.pane.clone()?)))?;
                // Said once typed: typing can still fail.
                let then = crate::chat::LineFor::Said {
                    log: Some((project.clone(), slug.clone())),
                    done: format!("Retro sent back: {agent} (agent {n})"),
                    failed: format!("Retro couldn't be sent back to {agent} (agent {n})"),
                    success: Some(format!("Sent the retro back to {agent}")),
                    doc: Some(DocFile::Retro),
                };
                Some((pane, then))
            }
            Origin::Run { id, .. } => {
                let run = of.run.as_ref()?;
                let what = run.what();
                let then = crate::chat::LineFor::Said {
                    log: None,
                    done: format!("{what} sent back"),
                    failed: format!("{what} couldn't be sent back"),
                    success: Some(format!("Sent the {} back", what.to_lowercase())),
                    doc: Some(DocFile::Proposal(*id)),
                };
                Some((run.pane.clone()?, then))
            }
        }
    }
}

/// File `found` as `filing::file` does, on the tracker of the team whose
/// settings are in `home`, read once; `run`: the run whose umbrella issue it
/// files. Blocks.
fn file_on_tracker(
    origin: &Origin,
    before: &Filing,
    found: &[Proposal],
    home: &Path,
    linear: Option<&crate::config::Linear>,
    run: Option<project_run::Run>,
) -> Went {
    let failed = |why: String| Went {
        failed: Some(why),
        ..Went::default()
    };
    let team = match crate::projects::team::read(home) {
        Ok(Some(team)) => team,
        Ok(None) => return failed("the project has no team settings".into()),
        Err(why) => return failed(why),
    };
    let conn = crate::inbox::tracker::Conn {
        tracker: &team.tracker,
        root: home,
        linear,
    };
    let umbrella = |titled: &[(String, String)]| {
        (run.as_ref()).map_or_else(Default::default, |r| project_run::umbrella(r, titled))
    };
    filing::file(
        origin,
        before,
        found,
        &team.ready_label,
        umbrella,
        |title, body, labels, mine| conn.file(title, body, labels, mine),
    )
}

impl crate::flow::engine::Engine {
    /// The proposals in `origin`'s file `path`, or `None`, said why.
    pub(super) fn proposals_read(&mut self, origin: &Origin, path: &Path) -> Option<Vec<Proposal>> {
        match read_proposals(origin, path) {
            Ok(found) => {
                // Read now: an earlier failure to is stale.
                self.drop_toasts_saying(UNREAD);
                Some(found)
            }
            Err((true, why)) => {
                self.show_error(why);
                None
            }
            Err((false, why)) => {
                self.show_warning(why);
                None
            }
        }
    }
}

impl crate::flow::engine::Engine {
    /// Retro proposals of feature `slug` were filed (`filed`): logged, its
    /// filing kept, and its agent's tab closed unless it still works.
    pub(crate) fn retro_filed(
        &mut self,
        project: &str,
        slug: &str,
        filing: Filing,
        filed: Vec<crate::inbox::tracker::Filed>,
    ) {
        let Some(f) = self.feature_mut(project, slug) else {
            return;
        };
        let now = feature::now();
        for one in &filed {
            f.log(
                now,
                format!("Retro proposal filed as {} ({})", one.key, one.url),
            );
        }
        f.keep_retro_filing(&filing);
        self.save_feature(project, slug);
        self.close_retro_agent(project, slug);
    }
}

impl Gerdr {
    /// The proposals `origin`'s agent wrote at `path`, read; the user hears
    /// why not.
    pub(super) fn proposals_read(&mut self, origin: &Origin, path: &Path) -> Option<Vec<Proposal>> {
        match read_proposals(origin, path) {
            Ok(found) => {
                // Read now: an earlier failure to is stale.
                self.drop_toasts(|t| t.text.starts_with(UNREAD));
                Some(found)
            }
            Err((true, why)) => {
                self.show_error(why);
                None
            }
            Err((false, why)) => {
                self.show_warning(why);
                None
            }
        }
    }

    /// Tell the agent in herdr pane `pane` of `project` `line`, if it still
    /// runs there: a pane back at its shell's prompt would run it.
    pub(super) fn tell_own_agent(
        &mut self,
        project: &str,
        pane: &str,
        line: &str,
        then: crate::chat::LineFor,
    ) -> Result<(), String> {
        let there = self.engine.view.pane_there(project, pane);
        if !there || crate::machines::work::split_pane(pane).is_some() {
            return Err(crate::features::stages::build::TAB_GONE.into());
        }
        let herdr = self.session.herdr.as_mut().ok_or("herdr isn't connected")?;
        if crate::panes::prepare::step(&herdr.process_info(pane))
            != crate::panes::prepare::Step::Busy
        {
            return Err(crate::features::stages::build::AGENT_QUIT.into());
        }
        self.type_to_agent(pane, line, then)
    }
}

/// The proposals `origin`'s agent wrote at `path`. Err with whether it is
/// an error, and what to say.
fn read_proposals(origin: &Origin, path: &Path) -> Result<Vec<Proposal>, (bool, String)> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err((false, origin.none_yet().into()));
        }
        Err(err) => {
            tracing::warn!("reading {}: {err}", path.display());
            return Err((true, format!("{UNREAD}: {err}")));
        }
    };
    origin.read(&text).map_err(|why| (false, why))
}
