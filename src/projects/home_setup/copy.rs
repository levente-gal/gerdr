//! The ignored files offered to a fresh clone from another checkout of its repository.

use std::{
    fs::{File, OpenOptions},
    path::{Component, Path, PathBuf},
};

use super::CopyFile;
use crate::{feature::layout::main_top, git::runner, machines::repos::same_url, sys::fs::private};

/// Folders nothing is copied out of, with any named a cache.
const SKIPPED: &[&str] = &[
    ".venv",
    "venv",
    "node_modules",
    "build",
    "dist",
    "out",
    "target",
    ".next",
    ".nuxt",
    ".gradle",
    ".tox",
    ".nox",
    ".features",
];

/// The ignored files worth copying into the repositories right under
/// `home` from other checkouts of them, in or at `checkouts`: the first of
/// each with any.
pub fn offer(home: &Path, checkouts: &[PathBuf]) -> Vec<CopyFile> {
    let mut sources: Vec<(PathBuf, String)> = Vec::new();
    // A feature's worktrees hold copies of its own.
    let ours = |dir: &&PathBuf| !dir.iter().any(|part| part == ".features");
    for dir in checkouts.iter().filter(ours) {
        for top in main_top(dir).into_iter().chain(repos_under(dir)) {
            if !sources.iter().any(|(seen, _)| *seen == top)
                && let Some(url) = origin(&top)
            {
                sources.push((top, url));
            }
        }
    }
    let mut files = Vec::new();
    for repo in repos_under(home) {
        let Some(url) = origin(&repo) else {
            continue;
        };
        let found = (sources.iter())
            .filter(|(top, other)| *top != repo && *other == url)
            .map(|(top, _)| worth_copying(top, &repo))
            .find(|found| !found.is_empty());
        files.extend(found.unwrap_or_default());
    }
    files
}

/// The main worktrees right under `dir`, by name.
fn repos_under(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = crate::sys::fs::canonical(dir).and_then(std::fs::read_dir) else {
        return Vec::new();
    };
    let mut repos: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|e| e.path())
        .filter(|path| path.join(".git").is_dir())
        .collect();
    repos.sort();
    repos
}

fn origin(repo: &Path) -> Option<String> {
    let url = runner::read(repo, &["remote", "get-url", "origin"])?;
    Some(same_url(&url)).filter(|url| !url.is_empty())
}

/// Whether the ignored file at `path` is copied unless the user says not
/// to; `None`: it isn't worth copying.
fn ticked(path: &str) -> Option<bool> {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let skipped = |folder: &str| {
        let folder = folder.to_lowercase();
        SKIPPED.contains(&folder.as_str())
            || folder.ends_with("cache")
            || folder.ends_with("caches")
    };
    if folders.split('/').any(skipped) {
        None
    } else if name == ".env" || name.starts_with(".env.") {
        Some(true)
    } else {
        [".sqlite3", ".sqlite", ".db"]
            .iter()
            .any(|end| name.ends_with(end))
            .then_some(false)
    }
}

/// What checkout `from` has that clone `to` lacks.
fn worth_copying(from: &Path, to: &Path) -> Vec<CopyFile> {
    let args = [
        "ls-files",
        "-z",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
    ];
    let Some(listing) = runner::read(from, &args) else {
        return Vec::new();
    };
    // git can list a folder and what is in it both.
    let folders: Vec<&str> = listing.split('\0').filter(|l| l.ends_with('/')).collect();
    let mut files: Vec<CopyFile> = listing
        .split('\0')
        .filter(|path| !folders.iter().any(|f| path.starts_with(f)))
        .filter_map(|path| {
            let file = CopyFile {
                from: from.join(path),
                to: to.join(path),
                ticked: ticked(path)?,
            };
            let plain = file.from.symlink_metadata().is_ok_and(|m| m.is_file());
            // Not ignored in the clone (the rule may be `from`'s alone), it
            // could be committed there.
            let fits = plain
                && file.to.symlink_metadata().is_err()
                && runner::read(to, &["check-ignore", "-q", "--", path]).is_some();
            fits.then_some(file)
        })
        .collect();
    files.sort_by(|a, b| a.from.cmp(&b.from));
    files
}

/// Copy the ticked of `files`, each to where nothing is; all are tried,
/// and the error names those that failed.
pub fn copy(files: &[CopyFile]) -> Result<(), String> {
    let failed: Vec<String> = files
        .iter()
        .filter(|f| f.ticked)
        .filter_map(|f| {
            let why = copy_one(&f.from, &f.to).err()?;
            Some(format!("Couldn't copy to {}: {why}", f.to.display()))
        })
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

fn copy_one(from: &Path, to: &Path) -> Result<(), String> {
    let said = |err: std::io::Error| err.to_string();
    let meta = from.symlink_metadata().map_err(said)?;
    if !meta.is_file() {
        return Err(format!("{} isn't a file", from.display()));
    }
    stays_inside(to)?;
    let mut source = File::open(from).map_err(said)?;
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(said)?;
    }
    let mut file = private(OpenOptions::new().write(true).create_new(true))
        .open(to)
        .map_err(said)?;
    let copied = std::io::copy(&mut source, &mut file)
        .and_then(|_| file.set_permissions(meta.permissions()));
    if copied.is_err() {
        // Half a file would be taken for the whole one.
        let _ = std::fs::remove_file(to);
    }
    copied.map_err(said)
}

/// Whether no link on the way from its repository's top to `to` leads
/// elsewhere. Above the top, links are the machine's (`/home`, say).
fn stays_inside(to: &Path) -> Result<(), String> {
    if to.components().any(|c| c == Component::ParentDir) {
        return Err("not a plain path".into());
    }
    for dir in to.ancestors().skip(1) {
        if dir.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
            return Err(format!("{} is a link", dir.display()));
        }
        if dir.join(".git").symlink_metadata().is_ok() {
            return Ok(());
        }
    }
    Err("not in a repository".into())
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;
    use crate::git::runner::tests::{Temp, run};

    /// A repository `name` of `origin`, ignoring what the tests put in it.
    fn repo(t: &Temp, name: &str, origin: &str) -> PathBuf {
        let dir = t.repo(name, "main");
        put(
            &dir,
            ".gitignore",
            ".env*\n*.db\n*.sqlite3\n*.log\n.venv/\nnode_modules/\ncache/\n",
        );
        run(&dir, &["add", "--", ".gitignore"]);
        run(&dir, &["commit", "-qm", "ignore"]);
        run(&dir, &["remote", "add", "origin", origin]);
        dir
    }

    fn put(dir: &Path, path: &str, text: &str) {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// The offer for `home`, by path from it.
    fn offered(home: &Path, checkouts: &[PathBuf]) -> Vec<(String, bool)> {
        offer(home, checkouts)
            .into_iter()
            .map(|f| {
                let to = f.to.strip_prefix(home).unwrap();
                (to.to_string_lossy().into_owned(), f.ticked)
            })
            .collect()
    }

    const ORIGIN: &str = "git@github.com:o/api.git";

    #[cfg(unix)]
    #[test]
    fn env_files_and_databases_are_offered_and_little_else() {
        let t = Temp::new();
        repo(&t, "home/api", ORIGIN);
        let old = repo(&t, "old/platform", "https://GitHub.com/o/api");
        for path in [
            ".env",
            ".env.local",
            "sub/.env",
            "dev.db",
            "db.sqlite3",
            "x.log",
            "build/a.db",
            ".venv/b.db",
            "web/node_modules/p/.env",
            "cache/.env",
            "tracked.txt",
        ] {
            put(&old, path, "x");
        }
        // Tracked, the file beside it comes alone in git's listing.
        for path in ["build/kept", "sub/kept"] {
            put(&old, path, "x");
            run(&old, &["add", "--", path]);
        }
        symlink("/etc/hostname", old.join(".env.link")).unwrap();
        put(&t.0, "home/api/.env.local", "mine");
        let home = t.0.join("home");
        let want: Vec<(String, bool)> = [
            ("api/.env", true),
            ("api/db.sqlite3", false),
            ("api/dev.db", false),
            ("api/sub/.env", true),
        ]
        .map(|(path, ticked)| (path.to_owned(), ticked))
        .into();
        // The repository's top, inside it, or the folder holding it.
        for checkout in [old.clone(), old.join("sub"), t.0.join("old")] {
            assert_eq!(offered(&home, &[checkout]), want);
        }
    }

    #[test]
    fn only_another_checkout_of_the_same_repository_offers() {
        let t = Temp::new();
        let home = t.0.join("home");
        let api = repo(&t, "home/api", ORIGIN);
        put(&api, ".env.own", "x");
        let other = repo(&t, "other", "git@github.com:o/app.git");
        put(&other, ".env", "x");
        let feature = repo(&t, "p/.features/f/api", ORIGIN);
        put(&feature, ".env", "x");
        let none = [home.clone(), api, other, feature, t.0.join("gone")];
        assert_eq!(offered(&home, &none), []);

        // The first with anything to copy wins.
        let empty = repo(&t, "empty", ORIGIN);
        let (one, two) = (repo(&t, "one", ORIGIN), repo(&t, "two", ORIGIN));
        put(&one, ".env", "1");
        put(&two, ".env", "2");
        put(&two, "x.db", "2");
        let files = offer(&home, &[empty, one.clone(), two]);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].from, one.join(".env"));
    }

    #[test]
    fn a_file_the_clone_wouldnt_ignore_isnt_offered() {
        let t = Temp::new();
        repo(&t, "home/api", ORIGIN);
        let old = repo(&t, "old", ORIGIN);
        put(&old, ".git/info/exclude", "*.sqlite\n");
        put(&old, "x.sqlite", "x");
        assert_eq!(offered(&t.0.join("home"), &[old]), []);
    }

    #[cfg(unix)]
    #[test]
    fn the_ticked_are_copied_as_they_are_and_nothing_is_overwritten() {
        let t = Temp::new();
        let to = t.repo("to", "main");
        let outside = t.0.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        symlink(&outside, to.join("away")).unwrap();
        symlink(outside.join("made"), to.join("dangling")).unwrap();
        put(&t.0, "from", "secret");
        let from = t.0.join("from");
        std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o640)).unwrap();
        put(&to, "there", "mine");
        let file = |path: &str, ticked| CopyFile {
            from: from.clone(),
            to: to.join(path),
            ticked,
        };
        let gone = CopyFile {
            from: t.0.join("gone"),
            to: to.join("gone"),
            ticked: true,
        };
        let err = copy(&[
            file("there", true),
            file("away/x", true),
            file("away/deep/x", true),
            file("dangling", true),
            file("../outside/y", true),
            gone,
            file("left", false),
            file("new/.env", true),
        ])
        .unwrap_err();
        assert_eq!(err.lines().count(), 6, "{err}");
        assert!(!err.contains("secret"));
        assert_eq!(std::fs::read_to_string(to.join("there")).unwrap(), "mine");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        assert!(!to.join("left").exists() && !to.join("gone").exists());
        let copied = to.join("new/.env");
        assert_eq!(std::fs::read_to_string(&copied).unwrap(), "secret");
        let mode = copied.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        assert_eq!(copy(&[file("left", false)]), Ok(()));
    }
}
