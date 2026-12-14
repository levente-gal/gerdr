//! A feature's own workspace: the workspace of its home project open on the
//! feature folder. Its agents, squash tab, Zed and pull request pages open
//! there, not in whichever workspace is active. It is a normal Terminal
//! workspace in every other way (close, rename, restart, agent cards,
//! inbox), found again by its folder: no record says it is a feature's.
//!
//! Its first tab is pinned: it holds the feature panel, takes no panes,
//! and can't be closed or moved, nor another tab put before it. The
//! workspace stays open with only that tab; closing the workspace, Ship
//! and Abandon close it.

#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
pub(crate) use desktop::feature_label;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    WorkspaceKind,
    feature::{Feature, Stage, Status},
};

/// How often a removal waiting for a closed feature workspace's panes to
/// go looks again, and how long it waits at most.
const GONE_POLL: Duration = Duration::from_millis(100);
const GONE_WAIT: Duration = Duration::from_secs(5);

/// The panes of `feature`'s agents it still has work for, which closing
/// old agent tabs leaves: its current stage's, the Build agent of a fix
/// round that is open, its conflicts and summary agents, and a research
/// agent at work.
pub(crate) fn panes_in_use(feature: &Feature) -> Vec<&str> {
    let current = feature.current().and_then(|s| feature.runs.get(&s));
    let fixing = (feature.fix_round.as_ref()).and_then(|_| feature.runs.get(&Stage::Build));
    let runs = current.into_iter().chain(fixing).map(|r| &r.pane);
    let shipping = &feature.shipping;
    let resolving = shipping.resolving.iter().map(|r| &r.pane);
    let summary = shipping.summary.iter().map(|r| &r.pane);
    let research = (feature.research.iter())
        .filter(|r| r.running())
        .map(|r| &r.pane);
    (runs.chain(resolving).chain(summary).chain(research))
        .filter_map(|pane| pane.as_deref())
        .collect()
}

/// Whether folders `a` and `b` are the same, through symlinks too. Only
/// folders of the same name are resolved, so most pairs cost nothing.
pub(crate) fn same_dir(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if a.file_name() != b.file_name() {
        return false;
    }
    matches!((crate::sys::fs::canonical(a), crate::sys::fs::canonical(b)), (Ok(a), Ok(b)) if a == b)
}

/// The first of `dirs` (workspace folders, in order) that is `dir`.
pub(crate) fn workspace_on<'a>(
    dirs: impl IntoIterator<Item = &'a Path>,
    dir: &Path,
) -> Option<usize> {
    dirs.into_iter().position(|d| same_dir(d, dir))
}

/// The feature of `all` (one project's) whose workspace is the one on
/// `dir`: any not abandoned, a shipped one whose workspace stayed open too.
pub(crate) fn feature_on<'a>(all: &'a [Feature], dir: &Path) -> Option<&'a Feature> {
    all.iter()
        .filter(|f| f.status != Status::Abandoned)
        .find(|f| same_dir(&f.dir, dir))
}

/// Those of `features` with no workspace among `dirs`: the sidebar's
/// Features section lists them, the others are their workspace's header.
pub(crate) fn without_workspace<'a>(
    features: Vec<&'a Feature>,
    dirs: &[&Path],
) -> Vec<&'a Feature> {
    features
        .into_iter()
        .filter(|f| workspace_on(dirs.iter().copied(), &f.dir).is_none())
        .collect()
}

/// What the confirm to remove a feature says of its open workspace, with
/// `running` running in it.
pub(crate) fn closing_text(running: &[String]) -> String {
    capitalized(&ending_text(false, running))
}

/// What ending a feature does to its workspace, with `running` running in
/// it: it closes, or (`keep`) its tabs but the feature tab do.
pub(crate) fn ending_text(keep: bool, running: &[String]) -> String {
    let (what, them) = match keep {
        false => ("its workspace closes", "it"),
        true => ("its other tabs close", "them"),
    };
    match running {
        [] => what.to_owned(),
        [one] => format!("{what}, and \u{201c}{one}\u{201d} running in {them} stops"),
        more => format!(
            "{what}, and the {} commands running in {them} stop",
            more.len()
        ),
    }
}

/// `text` with its first letter a capital.
pub(crate) fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::fixtures::{feature, repo};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-fws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn a_feature_workspace_is_found_by_its_folder_through_symlinks() {
        let root = scratch("find");
        let dir = root.join(".features").join("bulk");
        std::fs::create_dir_all(&dir).unwrap();
        let link = root.join("bulk");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let dirs = [other.as_path(), link.as_path()];
        assert_eq!(workspace_on(dirs, &dir), Some(1));
        assert_eq!(workspace_on([other.as_path()], &dir), None);
        // Gone folders still match by their path.
        let gone = root.join("gone");
        assert_eq!(workspace_on([gone.as_path()], &gone), Some(0));
        assert!(!same_dir(&gone, &root.join("x").join("gone")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn features_with_a_workspace_leave_the_features_section() {
        let mut a = feature("a", vec![repo("api", true)], 1);
        a.dir = "/work/.features/a".into();
        let mut b = feature("b", vec![repo("api", true)], 1);
        b.dir = "/work/.features/b".into();
        let all = [a, b];
        let dirs = [Path::new("/home"), Path::new("/work/.features/b")];
        let left: Vec<&str> = without_workspace(all.iter().collect(), &dirs)
            .iter()
            .map(|f| f.slug.as_str())
            .collect();
        assert_eq!(left, ["a"]);
        assert_eq!(
            feature_on(&all, Path::new("/work/.features/b")).map(|f| f.slug.as_str()),
            Some("b")
        );
        let mut abandoned = all.clone();
        abandoned[1].status = Status::Abandoned;
        assert!(feature_on(&abandoned, Path::new("/work/.features/b")).is_none());
    }

    #[test]
    fn only_agents_the_feature_still_has_work_for_are_in_use() {
        use crate::feature::agents::{ResearchRun, StageRun};
        // Discover, Plan, Plan review and Build done: Verify is on.
        let mut f = feature("bulk", vec![repo("api", true)], 4);
        assert_eq!(f.current(), Some(Stage::Verify));
        let run = |pane: &str| StageRun {
            pane: Some(pane.into()),
            ..Default::default()
        };
        f.runs.insert(Stage::Plan, run("plan"));
        f.runs.insert(Stage::Build, run("build"));
        f.runs.insert(Stage::Verify, run("verify"));
        let research = |pane: &str, done: Option<u64>| ResearchRun {
            pane: Some(pane.into()),
            started: Some(1),
            done,
            ..Default::default()
        };
        f.research = vec![research("asking", None), research("answered", Some(2))];
        assert_eq!(panes_in_use(&f), ["verify", "asking"]);
        // Done, the feature has work for none of its stage agents.
        f.marks = feature("bulk", Vec::new(), Stage::ALL.len()).marks;
        assert_eq!(panes_in_use(&f), ["asking"]);
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn a_feature_workspace_is_called_after_the_feature_unless_renamed() {
        let dir = Path::new("/work/.features/bulk");
        assert_eq!(feature_label("bulk", dir, "Bulk export"), "Bulk export");
        assert_eq!(feature_label("mine", dir, "Bulk export"), "mine");
        assert_eq!(closing_text(&[]), "Its workspace closes");
        assert_eq!(
            ending_text(true, &["claude".into()]),
            "its other tabs close, and \u{201c}claude\u{201d} running in them stops"
        );
        assert_eq!(ending_text(true, &[]), "its other tabs close");
        assert_eq!(capitalized(""), "");
        assert_eq!(
            closing_text(&["claude".into()]),
            "Its workspace closes, and \u{201c}claude\u{201d} running in it stops"
        );
    }
}
