//! A feature's patch-id: one id for the change it makes over all its
//! repositories, which stays the same while the change does (a rebase onto
//! a moved base keeps it) and differs once the code does.
//!
//! Per touched repository, `git diff <merge-base> HEAD | git patch-id
//! --stable` gives the id of its committed change against its base; the
//! feature's patch-id is `git hash-object` of the lines `<repo> <id>`, in
//! `Repo::key` order (a home repository's key is its name; a linked
//! project's are `<project>:<name>`, so they span every project). Only commits count: uncommitted changes are
//! reported apart (`Reading::dirty`), and a bound stage can't be marked
//! while there are any.
//!
//! Runs git: call it off the UI thread (checklist D3).

use std::collections::BTreeMap;

use super::{
    Feature, Repo,
    layout::{base_ref, base_tip, shown},
};

use crate::git::runner::{self, Reach};

/// What reading a feature's worktrees found.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Reading {
    /// The feature's patch-id: 40 hex digits. The same for a feature
    /// without commits as for any other one without.
    pub patch: String,
    /// Touched repositories with uncommitted changes (untracked files
    /// count, ignored ones don't), by `Repo::key`.
    pub dirty: Vec<String>,
    /// Repositories the feature doesn't touch whose worktree has changes,
    /// by `Repo::key`: those wouldn't ship.
    pub stray: Vec<String>,
    /// Those of `dirty` whose uncommitted changes are all to the project's
    /// memory files (`memory_file`): a stage that may not change the code
    /// can still leave them, for Build to commit.
    pub memory_only: Vec<String>,
    /// Per touched repository by `Repo::key`, its commits not in its base.
    pub commits: BTreeMap<String, usize>,
    /// Per touched repository by `Repo::key`, its HEAD: where a fix round's
    /// diff starts and ends (`fix_round::Trail`).
    pub heads: BTreeMap<String, String>,
    /// Unix seconds it was read, before the first git call.
    pub at: u64,
    /// Per touched repository by `Repo::key` whose code was built on another
    /// branch than its base (`sits_on`): that branch and the commit it is at.
    pub sits_on: BTreeMap<String, (String, String)>,
    /// Per touched repository by `Repo::key` whose base isn't the one every
    /// other touched repository has, while it has that branch too and its
    /// code doesn't hold it (`odd_base`): that branch and its commit. A base
    /// picked by mistake, found before an agent builds on it.
    pub odd_base: BTreeMap<String, (String, String)>,
    /// Per repository of `dirty` or `stray` by `Repo::key`, the paths of its
    /// uncommitted changes besides memory files, the first few: what a
    /// refusal names for the user to undo.
    #[serde(default)]
    pub code_paths: BTreeMap<String, Vec<String>>,
}

/// Read `feature`'s worktrees: its patch-id, and what isn't committed. An
/// error says which repository couldn't be read and why.
///
/// A touched repository without a change against its base adds nothing to
/// the patch-id, so the id of a feature without commits is always the
/// same.
pub fn read(feature: &Feature) -> Result<Reading, String> {
    let mut reading = Reading {
        at: super::now(),
        ..Reading::default()
    };
    let mut lines = String::new();
    for repo in feature.repos_by_key() {
        let name = &repo.key();
        if !repo.touched {
            if repo.worktree.is_dir()
                && let Some((_, paths)) = changed(repo)?
            {
                reading.stray.push(name.clone());
                reading.code_paths.insert(name.clone(), paths);
            }
            continue;
        }
        if !repo.worktree.is_dir() {
            return Err(format!("{name}: {} isn't there", shown(&repo.worktree)));
        }
        let (id, commits, mb) = committed(repo)?;
        if !id.is_empty() {
            lines.push_str(&format!("{name} {id}\n"));
        }
        reading.commits.insert(name.clone(), commits);
        if let Some(found) = sits_on(repo, &mb)? {
            reading.sits_on.insert(name.clone(), found);
        } else if let Some(found) = odd_base(feature, repo) {
            reading.odd_base.insert(name.clone(), found);
        }
        let head = runner::run(&repo.worktree, &["rev-parse", "HEAD"], Reach::Read)
            .map_err(|err| format!("{name}: couldn't read its HEAD: {err}"))?;
        reading.heads.insert(name.clone(), head.trim().to_owned());
        if let Some((memory, paths)) = changed(repo)? {
            reading.dirty.push(name.clone());
            if memory {
                reading.memory_only.push(name.clone());
            }
            reading.code_paths.insert(name.clone(), paths);
        }
    }
    let hash = runner::run_bytes(
        &feature.root,
        &["hash-object", "--stdin"],
        Reach::Read,
        Some(&lines.into_bytes()),
    )
    .map_err(|err| format!("couldn't hash the feature's change: {err}"))?;
    reading.patch = String::from_utf8_lossy(&hash).trim().to_owned();
    Ok(reading)
}

/// The patch-id of the change from `from` to `to` in `dir`: empty when it
/// changes nothing.
pub(super) fn diff_id(dir: &std::path::Path, from: &str, to: &str) -> Result<String, String> {
    let args = [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--binary",
        from,
        to,
    ];
    let diff = runner::run_bytes(dir, &args, Reach::Read, None)?;
    if diff.is_empty() {
        return Ok(String::new());
    }
    let out = runner::run_bytes(dir, &["patch-id", "--stable"], Reach::Read, Some(&diff))?;
    Ok(String::from_utf8_lossy(&out)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_owned())
}

/// The patch-id of `repo`'s own change as it stood at commit `at`, against
/// where `at` left its base (empty when it changes nothing): a base taken in
/// since, by a merge or a rebase, leaves it as it was.
pub fn own_id(repo: &Repo, at: &str) -> Result<String, String> {
    let name = repo.key();
    let mb = runner::run(
        &repo.worktree,
        &["merge-base", &base_ref(repo), at],
        Reach::Read,
    )
    .map_err(|err| format!("{name}: couldn't find where it left {}: {err}", repo.base))?;
    diff_id(&repo.worktree, mb.trim(), at).map_err(|err| format!("{name}: {err}"))
}

/// The patch-id of `repo`'s committed change against its base (empty when
/// it changes nothing), its commits not in the base, and where it left the
/// base.
fn committed(repo: &Repo) -> Result<(String, usize, String), String> {
    let name = &repo.key();
    let dir = &repo.worktree;
    let base = base_ref(repo);
    let mb = runner::run(dir, &["merge-base", &base, "HEAD"], Reach::Read)
        .map_err(|err| format!("{name}: couldn't find where it left {}: {err}", repo.base))?;
    let mb = mb.trim();
    let diff = runner::run_bytes(
        dir,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--binary",
            mb,
            "HEAD",
        ],
        Reach::Read,
        None,
    )
    .map_err(|err| format!("{name}: couldn't read its change: {err}"))?;
    let id = if diff.is_empty() {
        String::new()
    } else {
        let out = runner::run_bytes(dir, &["patch-id", "--stable"], Reach::Read, Some(&diff))
            .map_err(|err| format!("{name}: couldn't read its change: {err}"))?;
        String::from_utf8_lossy(&out)
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_owned()
    };
    let range = format!("{mb}..HEAD");
    let commits = runner::run(dir, &["rev-list", "--count", &range], Reach::Read)
        .map_err(|err| format!("{name}: couldn't count its commits: {err}"))?
        .trim()
        .parse()
        .unwrap_or(0);
    Ok((id, commits, mb.to_owned()))
}

/// The branch `repo`'s code was built on in place of its base, and the
/// commit it is at: a branch in the worktree's history past `mb`, where it
/// left the base, that isn't the base gone further. Of those, the one
/// furthest from `mb`, as the branches merged into it count too; the
/// feature's own branch, pushed or not, doesn't count.
// shortcut: a copy of the feature's own branch under another name counts as
// the furthest, upgrade if one shows up in practice.
fn sits_on(repo: &Repo, mb: &str) -> Result<Option<(String, String)>, String> {
    let name = repo.key();
    let base = base_tip(repo);
    let refs = runner::run(
        &repo.worktree,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname:short)",
            "--merged=HEAD",
            &format!("--no-merged={mb}"),
            &format!("--no-contains={base}"),
            "refs/heads",
            "refs/remotes",
        ],
        Reach::Read,
    )
    .map_err(|err| format!("{name}: couldn't list the branches it holds: {err}"))?;
    let own = repo.branch.as_deref().unwrap_or_default();
    let mut furthest: Option<(usize, String, String)> = None;
    for (oid, branch) in refs.lines().filter_map(|l| l.split_once(' ')) {
        let ours = branch == own || branch.ends_with(&format!("/{own}"));
        if ours || branch.ends_with("/HEAD") {
            continue;
        }
        let past = runner::run(
            &repo.worktree,
            &["rev-list", "--count", &format!("{mb}..{oid}")],
            Reach::Read,
        )
        .map_err(|err| format!("{name}: couldn't count the commits of {branch}: {err}"))?;
        let past = past.trim().parse().unwrap_or(0);
        if furthest.as_ref().is_none_or(|(n, _, _)| past > *n) {
            furthest = Some((past, branch.to_owned(), oid.to_owned()));
        }
    }
    Ok(furthest.map(|(_, branch, oid)| (branch, oid)))
}

/// The base `repo` of `feature` should likely have, and its commit: the one
/// every other touched repository has, at least two of them, when `repo`
/// has another, holds that branch too (or origin's), and its code doesn't
/// hold it yet. A feature whose repositories are made together from one
/// branch then catches a base mistyped or taken from what was checked out.
// shortcut: repositories whose bases differ by design (main and master) only
// warn when the odd one has a stale branch of the others' name past its own
// code, upgrade if that shows up in practice.
fn odd_base(feature: &Feature, repo: &Repo) -> Option<(String, String)> {
    let others: Vec<&str> = (feature.repos.iter())
        .filter(|r| r.touched && r.key() != repo.key())
        .map(|r| r.base.as_str())
        .collect();
    let common = *others.first()?;
    if others.len() < 2 || others.iter().any(|b| *b != common) || common == repo.base {
        return None;
    }
    let dir = &repo.worktree;
    let found = [common.to_owned(), format!("origin/{common}")]
        .into_iter()
        .find_map(|name| {
            let spec = format!("{name}^{{commit}}");
            let oid = runner::run(
                dir,
                &["rev-parse", "--verify", "--quiet", &spec],
                Reach::Read,
            )
            .ok()?;
            Some((name, oid.trim().to_owned()))
        });
    let (branch, oid) = found?;
    // `--is-ancestor` exits 1 for no, which `git` reads as an error.
    let held = runner::run(
        dir,
        &["merge-base", "--is-ancestor", &oid, "HEAD"],
        Reach::Read,
    )
    .is_ok();
    (!held).then_some((branch, oid))
}

impl Reading {
    /// Those of `dirty` with changes besides memory files: what a stage that
    /// may not change the code is refused for.
    pub fn code_dirty(&self) -> Vec<String> {
        (self.dirty.iter())
            .filter(|repo| !self.memory_only.contains(repo))
            .cloned()
            .collect()
    }
}

/// Whether `repo`'s worktree has uncommitted changes, untracked files
/// included: none for none, else whether they are all to memory files, and
/// the first few paths that aren't.
fn changed(repo: &Repo) -> Result<Option<(bool, Vec<String>)>, String> {
    runner::run(
        &repo.worktree,
        &["status", "--porcelain", "--untracked-files=all"],
        Reach::Read,
    )
    .map(|out| only_memory(&out).map(|memory| (memory, code_paths(&out))))
    .map_err(|err| format!("{}: couldn't tell what it has: {err}", repo.key()))
}

/// How many changed paths a refusal names.
const NAMED: usize = 3;

/// The first `NAMED` paths `git status --porcelain` output `status` changes
/// besides memory files, as git writes them.
fn code_paths(status: &str) -> Vec<String> {
    (status.lines())
        .filter(|line| line.len() > 3)
        .map(|line| line[3..].trim_matches('"'))
        .filter(|path| !path.split(" -> ").all(memory_file))
        .take(NAMED)
        .map(str::to_owned)
        .collect()
}

/// What `git status --porcelain` output `status` says: none for no
/// changes, else whether every changed path is a memory file.
fn only_memory(status: &str) -> Option<bool> {
    let mut paths = (status.lines())
        .filter(|line| line.len() > 3)
        .flat_map(|line| line[3..].split(" -> "))
        .peekable();
    paths.peek()?;
    Some(paths.all(|path| memory_file(path.trim_matches('"'))))
}

/// Whether `path`, from its repository's top, is one of the project's
/// memory files: a `GLOSSARY.md` or `GLOSSARY-MAP.md`, or under a
/// `docs/adr/` (see `assets/prompts/memory.md`).
fn memory_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    matches!(name, "GLOSSARY.md" | "GLOSSARY-MAP.md")
        || path.starts_with("docs/adr/")
        || path.contains("/docs/adr/")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::feature::tests::{Temp, commit, feature_over, link_over, run};

    #[test]
    fn changes_only_to_memory_files_are_told_apart() {
        assert_eq!(only_memory(""), None);
        assert_eq!(
            only_memory("?? GLOSSARY.md\n M docs/adr/0001-csv.md\n"),
            Some(true)
        );
        assert_eq!(only_memory("?? src/ordering/GLOSSARY.md\n"), Some(true));
        assert_eq!(only_memory(" M GLOSSARY.md\n M src/main.rs\n"), Some(false));
        let status = " M GLOSSARY.md\n M src/main.rs\n?? optics/\n?? a\n?? b\n";
        assert_eq!(code_paths(status), ["src/main.rs", "optics/", "a"]);
        // A rename counts both of its paths.
        assert_eq!(
            only_memory("R  src/a.rs -> docs/adr/0002-a.md\n"),
            Some(false)
        );
        assert!(!memory_file("docs/adrs.md") && !memory_file("MY-GLOSSARY.md"));
    }

    fn wt(f: &Feature, name: &str) -> PathBuf {
        f.repos
            .iter()
            .find(|r| r.name == name)
            .unwrap()
            .worktree
            .clone()
    }

    #[test]
    fn the_patch_holds_over_a_rebase_and_moves_with_a_commit() {
        let t = Temp::new();
        let f = feature_over(&t, &["api", "web"], &["docs"]);
        let empty = read(&f).unwrap();
        assert_eq!(empty.patch.len(), 40);
        assert_eq!(empty.commits["api"], 0);
        assert!(empty.dirty.is_empty() && empty.stray.is_empty());

        commit(&wt(&f, "api"), "login", "log in");
        let one = read(&f).unwrap();
        assert_ne!(one.patch, empty.patch);
        assert_eq!(one.commits["api"], 1);
        assert_eq!(one.commits["web"], 0);

        // The base moves on and the branch is rebased onto it.
        let api = &f.repos[0].main;
        commit(api, "other", "elsewhere");
        run(&wt(&f, "api"), &["rebase", "-q", "main"]);
        assert_eq!(read(&f).unwrap().patch, one.patch);

        // Uncommitted changes and untracked files don't change it.
        std::fs::write(wt(&f, "api").join("login"), "changed").unwrap();
        std::fs::write(wt(&f, "web").join("new"), "x").unwrap();
        let dirty = read(&f).unwrap();
        assert_eq!(dirty.patch, one.patch);
        assert_eq!(dirty.dirty, ["api", "web"]);

        run(&wt(&f, "api"), &["commit", "-qam", "more"]);
        let two = read(&f).unwrap();
        assert_ne!(two.patch, one.patch);
        assert_eq!(two.commits["api"], 2);
        assert_eq!(two.dirty, ["web"]);
    }

    #[test]
    fn a_base_taken_in_leaves_the_own_change_and_a_review_has_nothing_new() {
        use crate::feature::review_import::since_review;
        let t = Temp::new();
        let f = feature_over(&t, &["api"], &[]);
        let api = wt(&f, "api");
        commit(&api, "login", "log in");
        let head = |dir: &std::path::Path| run(dir, &["rev-parse", "HEAD"]).trim().to_owned();
        let reviewed: BTreeMap<String, String> = [("api".to_owned(), head(&api))].into();
        let own = own_id(&f.repos[0], &head(&api)).unwrap();
        // The base moves on and is merged in: the own change is the same.
        commit(&f.repos[0].main, "other", "elsewhere");
        run(&api, &["merge", "-q", "--no-edit", "main"]);
        assert_eq!(own_id(&f.repos[0], &head(&api)).unwrap(), own);
        let since = since_review(&f, &reviewed).unwrap();
        assert!(since.base_only(), "{since:?}");
        assert_eq!(since.moved, 1);
        // A change of its own after that is the reviewer's again.
        commit(&api, "logout", "log out");
        let since = since_review(&f, &reviewed).unwrap();
        assert!(!since.base_only(), "{since:?}");
        assert!(since.files.contains(&"logout".to_owned()), "{since:?}");
    }

    #[test]
    fn a_linked_projects_repos_count_by_their_keys() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        let alone = read(&f).unwrap();
        link_over(&t, &mut f, "other", &["api", "docs"], &["docs"]);
        let linked = read(&f).unwrap();
        // Linked repositories without commits change nothing.
        assert_eq!(linked.patch, alone.patch);
        assert_eq!(
            linked.commits.keys().collect::<Vec<_>>(),
            ["api", "other:api"]
        );
        commit(&f.repos[1].worktree.clone(), "x", "linked change");
        let one = read(&f).unwrap();
        assert_ne!(one.patch, alone.patch);
        assert_eq!(one.commits["other:api"], 1);
        assert_eq!(one.commits["api"], 0);
        // The same change in the home repository is another patch.
        let u = Temp::new();
        let g = feature_over(&u, &["api"], &[]);
        commit(&g.repos[0].worktree.clone(), "x", "linked change");
        assert_ne!(read(&g).unwrap().patch, one.patch);
        std::fs::write(f.repos[2].worktree.join("a"), "changed").unwrap();
        std::fs::write(f.repos[1].worktree.join("b"), "new").unwrap();
        let r = read(&f).unwrap();
        assert_eq!(r.stray, ["other:docs"]);
        assert_eq!(r.dirty, ["other:api"]);
    }

    #[test]
    fn a_branch_built_on_another_than_its_base_says_which() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api"], &[]);
        let (main, w) = (f.repos[0].main.clone(), wt(&f, "api"));
        commit(&w, "login", "log in");
        // Its base going on, a pushed copy of its own branch, a backup of it:
        // none of them is another base.
        commit(&main, "other", "elsewhere");
        run(&w, &["rebase", "-q", "main"]);
        run(&main, &["update-ref", "refs/remotes/origin/main", "main"]);
        run(&w, &["update-ref", "refs/remotes/origin/feature/f", "HEAD"]);
        assert!(read(&f).unwrap().sits_on.is_empty());

        // Rebased onto another branch: that one, not one merged into it.
        run(&main, &["checkout", "-qb", "port", "main~1"]);
        commit(&main, "fix", "fix work");
        run(&main, &["branch", "fix"]);
        commit(&main, "port", "port work");
        run(&main, &["checkout", "-q", "main"]);
        run(&w, &["rebase", "-q", "--onto", "port", "main"]);
        let port = run(&main, &["rev-parse", "port"]).trim().to_owned();
        let r = read(&f).unwrap();
        assert_eq!(r.sits_on["api"], ("port".to_owned(), port.clone()));

        // With that branch its base, all is well.
        (f.repos[0].base, f.repos[0].base_commit) = ("port".into(), port);
        assert!(read(&f).unwrap().sits_on.is_empty());
    }

    #[test]
    fn a_base_unlike_the_other_repositories_says_theirs() {
        let t = Temp::new();
        let mut f = feature_over(&t, &["api", "web", "db"], &[]);
        assert!(read(&f).unwrap().odd_base.is_empty());
        // The others start from `port`, which api has too, past its own code.
        let api = f.repos[0].main.clone();
        run(&api, &["checkout", "-qb", "port"]);
        commit(&api, "port", "port work");
        run(&api, &["checkout", "-q", "main"]);
        let port = run(&api, &["rev-parse", "port"]).trim().to_owned();
        for repo in &mut f.repos[1..] {
            run(&repo.main, &["branch", "port"]);
            repo.base = "port".into();
        }
        let r = read(&f).unwrap();
        assert_eq!(r.odd_base["api"], ("port".to_owned(), port.clone()));
        assert_eq!(r.odd_base.len(), 1);
        // Its code holding that branch, nothing is odd.
        run(&wt(&f, "api"), &["merge", "-q", "--ff-only", "port"]);
        assert!(read(&f).unwrap().odd_base.is_empty());
        // One other repository alone says nothing.
        f.repos.pop();
        run(&wt(&f, "api"), &["reset", "-q", "--hard", "main"]);
        assert!(read(&f).unwrap().odd_base.is_empty());
    }

    #[test]
    fn changes_where_the_feature_doesnt_go_are_stray() {
        let t = Temp::new();
        let f = feature_over(&t, &["api", "docs"], &["docs"]);
        assert!(read(&f).unwrap().stray.is_empty());
        std::fs::write(wt(&f, "docs").join("a"), "changed").unwrap();
        let r = read(&f).unwrap();
        assert_eq!(r.stray, ["docs"]);
        assert!(r.dirty.is_empty());
        assert!(!r.commits.contains_key("docs"));

        std::fs::remove_dir_all(wt(&f, "api")).unwrap();
        let err = read(&f).unwrap_err();
        assert!(err.starts_with("api: "), "{err}");
    }
}
