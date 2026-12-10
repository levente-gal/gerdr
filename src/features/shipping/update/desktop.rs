//! What a gerdr with a window adds to `update`.

use super::*;
use crate::{Gerdr, ui::confirm::Then};

impl Gerdr {
    /// Ask before taking the bases of repositories `repos` into feature
    /// `slug`'s branch, `way`, saying what follows.
    pub(crate) fn ask_update_base(
        &mut self,
        project: &str,
        slug: &str,
        repos: Vec<String>,
        way: UpdateWay,
    ) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        if let Some(pull) = feature.pull() {
            return self.show_warning(format!(
                "#{} takes its base in on GitHub: a review doesn't update it",
                pull.number
            ));
        }
        if self.feature_busy(project, slug) {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        if repos.is_empty() {
            return self.show_warning(format!(
                "Nothing of \u{201c}{title}\u{201d} is behind its base now"
            ));
        }
        let branch = feature.branch();
        let bases: Vec<&str> = (repos.iter())
            .map(|key| feature.repo(key).map_or("its base", |r| r.base.as_str()))
            .collect();
        let base = match bases.as_slice() {
            [first, rest @ ..] if rest.iter().all(|b| b == first) => *first,
            _ => "their bases",
        };
        let names = repos.join(", ");
        let question = match way {
            UpdateWay::Merge => format!("Merge {base} into {branch} of {names}?"),
            UpdateWay::Rebase => format!("Rebase {branch} of {names} onto {base}?"),
        };
        let mut body = "Then Verify runs again, AI review and Code review look at what \
                        changed, and Manual test comes back with what was found kept."
            .to_owned();
        if way == UpdateWay::Rebase {
            body.push_str(
                "\n\nRebasing rewrites the branch's commits: the next push replaces \
                 what origin has.",
            );
        }
        let then = Then::UpdateBase {
            project: project.to_owned(),
            slug: slug.to_owned(),
            repos,
            way,
        };
        let go = match way {
            UpdateWay::Merge => "Merge",
            UpdateWay::Rebase => "Rebase",
        };
        self.ask(question, body, go, then);
    }

    /// Ask before merging their bases into every repository of feature
    /// `slug` that is behind with no conflict, as its last check read them.
    pub(crate) fn ask_update_all_bases(&mut self, project: &str, slug: &str) {
        let repos = behind_clean(self.last_probe(project, slug));
        self.ask_update_base(project, slug, repos, UpdateWay::Merge);
    }
}
