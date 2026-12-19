//! Taking a base into a shipping feature's branch, from Ship's page: a pull
//! request that waited while its base moved on is brought up to date, by a
//! merge or a rebase in the feature's worktree. The feature then goes
//! through Verify again, as the code it would merge changed.

#[cfg(feature = "desktop")]
mod desktop;

use crate::feature::{self, UpdateWay};

/// The repositories behind their base with no conflict, as `probe` read
/// them.
pub(crate) fn behind_clean(probe: Option<&crate::feature::ship::Probe>) -> Vec<String> {
    (probe.into_iter())
        .flat_map(|p| p.bases.iter())
        .filter(|(_, state)| state.clean())
        .map(|(key, _)| key.clone())
        .collect()
}

/// What taking the bases of repositories `repos` into `feature`'s branch
/// the `way` asked asks: its question, body and button; why not (a review,
/// `busy`, nothing behind).
pub(crate) fn update_base_ask(
    feature: &feature::Feature,
    busy: bool,
    repos: &[String],
    way: UpdateWay,
) -> Result<(String, String, &'static str), String> {
    let title = &feature.title;
    if let Some(pull) = feature.pull() {
        return Err(format!(
            "#{} takes its base in on GitHub: a review doesn't update it",
            pull.number
        ));
    }
    if busy {
        return Err(format!(
            "\u{201c}{title}\u{201d} is busy; try again once it is done"
        ));
    }
    if repos.is_empty() {
        return Err(format!(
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
    let go = match way {
        UpdateWay::Merge => "Merge",
        UpdateWay::Rebase => "Rebase",
    };
    Ok((question, body, go))
}
