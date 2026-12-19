//! Conflicts taking a base into a shipping feature's branch, from Ship's
//! page, the way other changes go: an agent plans how to resolve them for
//! the user to review, or resolves them at once. It takes on every
//! repository that conflicts at once. To resolve, gerdr starts the merges in
//! the feature's worktrees and one agent finishes them in a tab; once their
//! commits land, the feature goes back to Verify as any update from the base
//! does (`Feature::updated_from_base`).

#[cfg(feature = "desktop")]
mod desktop;

use crate::feature::{
    self, Taking,
    ship::{self, MergeBegun},
    store,
};

/// The next turn at conflicts in data dir `data`: past any whose files are
/// there, its plan and questions or its prompt (`conflicts-<n>.md`,
/// `conflicts-plan-<n>.md`), so an old plan is never taken for this one's
/// nor an old prompt, or its agent's chat, written over.
pub(crate) fn next_turn(data: &std::path::Path) -> u32 {
    let names = [data.to_path_buf(), data.join("prompts")]
        .into_iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.file_name().to_string_lossy().into_owned());
    let taken = names
        .filter_map(|name| {
            let rest = name.strip_prefix("conflicts-")?;
            let rest = rest.strip_prefix("plan-").unwrap_or(rest);
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u32>().ok()
        })
        .max()
        .unwrap_or(0);
    taken + 1
}

/// The repositories as a prompt lists them: each worktree `dirs` has for
/// it, what it takes in and its conflicted files. Those that merged cleanly
/// are left out: nothing is left there to do.
pub(crate) fn listed(repos: &[Taking], dirs: &[(String, String)], planning: bool) -> String {
    let doing = match planning {
        true => "would conflict in",
        false => "merged in, stopped on conflicts in",
    };
    (repos.iter())
        .filter(|t| planning || !t.files.is_empty())
        .map(|t| {
            let dir = (dirs.iter())
                .find(|(key, _)| *key == t.repo)
                .map_or(t.repo.as_str(), |(_, dir)| dir.as_str());
            let files: String = t.files.iter().map(|f| format!("\n  - {f}")).collect();
            format!("- {dir}: {} {doing}:{files}", t.onto)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Start the merges of `repos` (each with the files its base conflicts
/// in) of `feature`, or for `planning` only read what each takes in: every
/// worktree is checked before any merge starts. Those that started, and
/// why the rest didn't.
pub(crate) fn begin_all(
    feature: &feature::Feature,
    repos: Vec<(String, Vec<String>)>,
    planning: bool,
) -> (Vec<(String, MergeBegun)>, Option<String>) {
    if !planning {
        let unready: Vec<String> = (repos.iter())
            .filter_map(|(repo, _)| ship::conflict_merge_ready(feature, repo).err())
            .collect();
        if !unready.is_empty() {
            return (Vec::new(), Some(unready.join("; ")));
        }
    }
    let mut begun = Vec::new();
    for (repo, known) in repos {
        let one = match planning {
            true => ship::conflict_ends(feature, &repo).map(|ends| MergeBegun {
                files: known,
                ..ends
            }),
            false => ship::begin_conflict_merge(feature, &repo),
        };
        match one {
            Ok(b) => begun.push((repo, b)),
            // Those begun go on to the agent, and can be stopped there.
            Err(why) => return (begun, Some(why)),
        }
    }
    (begun, None)
}

/// What stopping the conflicts `resolving` takes on asks: its question and
/// body.
pub(crate) fn stop_resolving_words(resolving: &crate::feature::Resolving) -> (String, String) {
    // The question stays one line: past two, a count; the body names them.
    let names = match resolving.repos.len() {
        0..=2 => resolving.names(),
        n => format!("{n} repositories"),
    };
    match (resolving.planning, resolving.repos.len()) {
        (true, 0..=2) => (
            format!("Stop planning the conflicts of {names}?"),
            "The plan, if written, stays. Its agent's tab stays open.".to_owned(),
        ),
        (true, _) => (
            format!("Stop planning the conflicts of {names}?"),
            format!(
                "Of {}. The plan, if written, stays. Its agent's tab stays open.",
                resolving.names()
            ),
        ),
        (false, 1) => (
            format!("Stop the merge in {names}?"),
            format!(
                "The merge of {} is aborted: what was resolved goes, and the branch \
                 stays as it was. Its agent's tab stays open: close it too.",
                resolving.onto()
            ),
        ),
        (false, _) => (
            format!("Stop the merges in {names}?"),
            "Merges not committed yet are aborted; committed ones stay. Its agent's tab \
             stays open."
                .to_owned(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{Taking, listed, next_turn};

    /// The prompt lists each repository by its worktree with its files;
    /// resolving, one that merged cleanly is left out.
    #[test]
    fn the_prompt_lists_each_repository_with_its_files() {
        let take = |repo: &str, files: &[&str]| Taking {
            repo: repo.into(),
            onto: "origin/main".into(),
            onto_sha: "b".into(),
            before: "a".into(),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
        };
        let repos = [take("api", &["a.rs", "b.rs"]), take("web", &[])];
        let dirs = [("api".to_owned(), "/w/x/api".to_owned())];
        assert_eq!(
            listed(&repos, &dirs, false),
            "- /w/x/api: origin/main merged in, stopped on conflicts in:\n  - a.rs\n  - b.rs"
        );
        assert_eq!(
            listed(&repos, &dirs, true),
            "- /w/x/api: origin/main would conflict in:\n  - a.rs\n  - b.rs\n\
             - web: origin/main would conflict in:"
        );
    }

    #[test]
    fn a_turn_at_conflicts_comes_after_any_with_files_or_prompts() {
        let data = std::env::temp_dir().join(format!("gerdr-turns-{}", std::process::id()));
        std::fs::create_dir_all(data.join("prompts")).unwrap();
        assert_eq!(next_turn(&data), 1);
        // A turn that wrote no plan nor questions still left its prompt.
        std::fs::write(data.join("prompts").join("conflicts-1.md"), "x").unwrap();
        assert_eq!(next_turn(&data), 2);
        std::fs::write(data.join("prompts").join("conflicts-plan-3.md"), "x").unwrap();
        assert_eq!(next_turn(&data), 4);
        std::fs::write(data.join("conflicts-4-questions.md"), "x").unwrap();
        assert_eq!(next_turn(&data), 5);
        std::fs::remove_dir_all(&data).unwrap();
    }
}
