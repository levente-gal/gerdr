//! The shell's steps of a retro's or a project run's proposals approved,
//! filed and sent back, the same for both (`feature::filing` decides). Each
//! kind's own: where it keeps them, its agent, and making a feature.

#[cfg(feature = "desktop")]
mod desktop;

use super::*;
use crate::feature::{
    filing::{self, Filing, Origin, Went},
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
