//! What a gerdr with a window adds to `summary`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// Open feature `slug`'s summary to edit, written or not yet; a pull
    /// request's review's text, but its `own` repositories' summary.
    pub(crate) fn edit_ship_summary(&mut self, project: &str, slug: &str, own: bool) {
        // A pull request's review has its own words over its comments.
        let file = match self.feature(project, slug).and_then(|f| f.pull()) {
            Some(_) if !own => crate::feature::pr_submit::BODY_FILE,
            _ => SUMMARY_FILE,
        };
        let path = store::dir(None, project, slug).join(file);
        if !path.exists()
            && let Err(err) = std::fs::write(&path, "")
        {
            tracing::warn!("making {}: {err}", path.display());
            return self.show_error(format!("Couldn't make {}: {err}", path.display()));
        }
        self.open_in_zed(&path, crate::panes::launch::Place::Tab, "the summary");
    }
}
