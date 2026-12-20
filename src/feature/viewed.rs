//! Code review's viewed ticks: the files of the feature's diff the user
//! marked viewed, each kept with the blob it had then. A file whose blob
//! changed since reads as not viewed, marked "changed"; the others keep
//! their tick across code changes.
//!
//! Keyed `<repo>/<path>`: the repository's folder name (`Repo::name`) and
//! the path from its top folder. The blob is the file's committed one on
//! the feature's branch (`git diff --raw <base>...HEAD`'s new blob); a
//! deleted file's is all zeros.
//!
//! Files with changes not committed: the diff shows them as they are on
//! disk, which no committed blob is. Such a file can't be ticked (commit
//! it first), and one ticked before reads as not viewed ("not committed"),
//! not as changed, while its committed blob is still the one ticked: its
//! tick comes back once those changes are undone, and once committed the
//! new blob makes it changed. An untracked file has no committed blob at
//! all: it can't be ticked either.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use serde::{Deserialize, Serialize};

use super::{Repo, layout::base_ref};
use crate::git::diff_read::Seen;
use crate::git::runner::{self, Reach};
use crate::{git::diff::FileDiff, git::runner::Since};

/// The viewed files, in the feature record (`Feature::viewed`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Viewed(pub BTreeMap<String, String>);

/// A file's tick, as shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tick {
    No,
    Yes,
    /// Viewed, but the file changed since.
    Changed,
}

/// The key of file `path` of repository `repo`.
pub fn key(repo: &str, path: &str) -> String {
    format!("{repo}/{path}")
}

/// Why a file can't be ticked: it has changes not committed.
pub const NOT_COMMITTED: &str = "Commit it first: viewed marks the committed file";

/// A file `Viewed::set_many` goes over: its key, its committed blob and
/// whether it has changes not committed.
pub type ManyFile = (String, Option<String>, bool);

impl Viewed {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The tick of file `key`, whose committed blob is `blob` (none for
    /// one not committed), `dirty` when it has changes not committed.
    /// Changed only when another blob was committed: changes on disk alone
    /// leave it unticked, as not committed, not changed since viewed.
    pub fn tick(&self, key: &str, blob: Option<&str>, dirty: bool) -> Tick {
        match (self.0.get(key), blob) {
            (None, _) => Tick::No,
            (Some(kept), Some(blob)) if kept != blob => Tick::Changed,
            (Some(_), Some(_)) if !dirty => Tick::Yes,
            (Some(_), _) => Tick::No,
        }
    }

    /// Toggle file `key`'s tick: a ticked one (as `Yes`) is unticked;
    /// another ticked on `blob`. Refused, with why, for a file with
    /// changes not committed. Whether it is ticked now.
    pub fn toggle(
        &mut self,
        key: &str,
        blob: Option<&str>,
        dirty: bool,
    ) -> Result<bool, &'static str> {
        if self.tick(key, blob, dirty) == Tick::Yes {
            self.0.remove(key);
            return Ok(false);
        }
        match blob {
            Some(blob) if !dirty => {
                self.0.insert(key.to_owned(), blob.to_owned());
                Ok(true)
            }
            _ => Err(NOT_COMMITTED),
        }
    }

    /// Toggle `files` as one, as a folder's or a repository's checkbox does:
    /// those that can be ticked are, unless they all are already, and then
    /// they are unticked. How many were left out as they can't be ticked;
    /// refused, with why, when none can be.
    pub fn set_many(&mut self, files: &[ManyFile]) -> Result<usize, &'static str> {
        let can = |(_, blob, dirty): &&ManyFile| blob.is_some() && !*dirty;
        let able: Vec<&ManyFile> = files.iter().filter(can).collect();
        if able.is_empty() {
            return Err(NOT_COMMITTED);
        }
        let all = (able.iter())
            .all(|(key, blob, dirty)| self.tick(key, blob.as_deref(), *dirty) == Tick::Yes);
        if all {
            for (key, ..) in able {
                self.0.remove(key);
            }
            return Ok(0);
        }
        for (key, blob, _) in &able {
            if let Some(blob) = blob {
                self.0.insert(key.clone(), blob.clone());
            }
        }
        Ok(files.len() - able.len())
    }
}

/// What code review reads of one touched repository, off the UI thread:
/// its changes since it forked from its base, their diff, each changed
/// file's committed blob and the files with changes not committed.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Read {
    pub since: Since,
    pub files: Vec<FileDiff>,
    /// By path: the new blob of `git diff --raw <fork> HEAD`.
    pub blobs: BTreeMap<String, String>,
    /// Paths with changes not committed, or untracked.
    pub dirty: BTreeSet<String>,
    /// By path, for each file viewed on another committed blob than its
    /// own now: what changed since, from the blob viewed to this one.
    pub since_viewed: BTreeMap<String, FileDiff>,
    /// What it was read from, to tell the next read nothing changed; none
    /// when that can't be told.
    pub seen: Option<Seen>,
}

/// Read `repo`'s worktree against its base (see `Read`), `kept` the blobs
/// its files were viewed on, by path; slow, run it off the UI thread. None
/// when it stands as `seen`, the last read's, had it: only its changed
/// files are listed then, no diff read.
pub fn read(
    repo: &Repo,
    kept: &BTreeMap<String, String>,
    seen: Option<&Seen>,
) -> Option<Result<Read, String>> {
    let dir = &repo.worktree;
    let since = match crate::git::runner::changes_since(dir, Some(&base_ref(repo))) {
        Ok(since) => since,
        Err(why) => return Some(Err(why)),
    };
    // Taken before the diff is read: a change during it reads again next.
    // Read against its base, the commit checked out and the blobs its
    // files were viewed on.
    let head = crate::git::runner::head_oid(dir).unwrap_or_default();
    let mut of = vec![since.base.clone(), since.commits.to_string(), head];
    of.extend(kept.iter().map(|(path, blob)| format!("{path}\0{blob}")));
    let now = Seen::of(dir, &since.changes, of);
    if Seen::same(now.as_ref(), seen) {
        return None;
    }
    Some(read_since(repo, kept, since).map(|read| Read { seen: now, ..read }))
}

/// `read`, of the changes `since` its base.
fn read_since(repo: &Repo, kept: &BTreeMap<String, String>, since: Since) -> Result<Read, String> {
    let dir = &repo.worktree;
    let files = crate::git::runner::repo_diff_from(dir, &since.changes, Some(&since.base));
    let args = [
        "diff",
        "--raw",
        "-z",
        "--no-abbrev",
        "-M",
        &since.base,
        "HEAD",
    ];
    let blobs = parse_raw(&runner::run_bytes(dir, &args, Reach::Read, None)?);
    let status = ["status", "--porcelain", "-z", "--untracked-files=all"];
    let dirty = parse_status(&runner::run_bytes(dir, &status, Reach::Read, None)?);
    let since_viewed = (since_viewed_files(kept, &blobs, &dirty).into_iter())
        .filter_map(|(path, from, to)| {
            let file = crate::git::runner::blob_diff(dir, &from, &to, &path)?;
            Some((path, file))
        })
        .collect();
    Ok(Read {
        since,
        files,
        blobs,
        dirty,
        since_viewed,
        seen: None,
    })
}

/// The files of `kept` (viewed, by path, on a blob) whose committed blob in
/// `blobs` is another now, with no changes in `dirty` on top: each with the
/// blob viewed and the one now. Not one added or deleted since: that has
/// no blob on one side.
pub fn since_viewed_files(
    kept: &BTreeMap<String, String>,
    blobs: &BTreeMap<String, String>,
    dirty: &BTreeSet<String>,
) -> Vec<(String, String, String)> {
    let none = |blob: &str| blob.bytes().all(|b| b == b'0');
    (kept.iter())
        .filter(|(path, _)| !dirty.contains(*path))
        .filter_map(|(path, from)| {
            let to = blobs.get(path)?;
            (to != from && !none(to) && !none(from))
                .then(|| (path.clone(), from.clone(), to.clone()))
        })
        .collect()
}

/// What the commits of the repository at `dir` from `from` to `to` (HEAD for
/// none) changed, as a fix round's diff shows it: no blobs to tick, nothing
/// uncommitted. Slow, run it off the UI thread.
pub fn read_span(dir: &Path, from: &str, to: Option<&str>) -> Result<Read, String> {
    let to = to.unwrap_or("HEAD");
    let (changes, files) = crate::git::runner::range_diff(dir, from, to)?;
    let commits = crate::git::runner::count_commits(dir, &format!("{from}..{to}"));
    Ok(Read {
        since: Since {
            base: from.to_owned(),
            commits,
            changes,
        },
        files,
        ..Read::default()
    })
}

/// The new blob of each path in `git diff --raw -z --no-abbrev` output;
/// a rename's or copy's under its new path.
pub fn parse_raw(out: &[u8]) -> BTreeMap<String, String> {
    let text = String::from_utf8_lossy(out);
    let mut parts = text.split('\0');
    let mut blobs = BTreeMap::new();
    while let Some(meta) = parts.next() {
        let Some(meta) = meta.strip_prefix(':') else {
            continue;
        };
        let fields: Vec<&str> = meta.split(' ').collect();
        let (Some(blob), Some(status)) = (fields.get(3), fields.get(4)) else {
            continue;
        };
        // A rename or copy names the old path, then the new.
        if status.starts_with(['R', 'C']) {
            parts.next();
        }
        if let Some(path) = parts.next() {
            blobs.insert(path.to_owned(), (*blob).to_owned());
        }
    }
    blobs
}

/// The paths `git status --porcelain -z` lists: changed in the index or
/// on disk, or untracked; a rename's new path.
pub fn parse_status(out: &[u8]) -> BTreeSet<String> {
    let text = String::from_utf8_lossy(out);
    let mut parts = text.split('\0');
    let mut dirty = BTreeSet::new();
    while let Some(entry) = parts.next() {
        let (Some(code), Some(path)) = (entry.get(..2), entry.get(3..)) else {
            continue;
        };
        dirty.insert(path.to_owned());
        // A rename's old path comes next.
        if code.contains(['R', 'C']) {
            parts.next();
        }
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_holds_while_the_committed_blob_is_the_one_viewed() {
        let mut v = Viewed::default();
        let k = key("api", "src/a.rs");
        assert_eq!(k, "api/src/a.rs");
        assert_eq!(v.tick(&k, Some("b1"), false), Tick::No);
        assert_eq!(v.toggle(&k, Some("b1"), false), Ok(true));
        assert_eq!(v.tick(&k, Some("b1"), false), Tick::Yes);
        // Committed again: changed since viewed.
        assert_eq!(v.tick(&k, Some("b2"), false), Tick::Changed);
        // Changes not committed alone: not viewed, not changed; can't be
        // ticked. Committed over them, changed.
        assert_eq!(v.tick(&k, Some("b1"), true), Tick::No);
        assert_eq!(v.tick(&k, Some("b2"), true), Tick::Changed);
        assert_eq!(v.tick(&k, None, true), Tick::No);
        assert_eq!(v.toggle(&k, Some("b1"), true), Err(NOT_COMMITTED));
        assert_eq!(v.toggle(&k, None, false), Err(NOT_COMMITTED));
        // A changed one ticks again on its new blob; a ticked one unticks.
        assert_eq!(v.toggle(&k, Some("b2"), false), Ok(true));
        assert_eq!(v.0.get(&k).map(String::as_str), Some("b2"));
        assert_eq!(v.toggle(&k, Some("b2"), false), Ok(false));
        assert!(v.is_empty());
    }

    #[test]
    fn many_files_tick_as_one_leaving_out_those_not_committed() {
        let mut v = Viewed::default();
        let file = |k: &str, blob: Option<&str>, dirty| (k.to_owned(), blob.map(Into::into), dirty);
        let files = [
            file("a", Some("b1"), false),
            file("b", Some("b2"), false),
            file("c", Some("b3"), true),
            file("d", None, false),
        ];
        // Some ticked: the rest are, and the two that can't be are told of.
        v.0.insert("a".into(), "b1".into());
        assert_eq!(v.set_many(&files), Ok(2));
        assert_eq!(v.0.len(), 2);
        assert_eq!(v.tick("b", Some("b2"), false), Tick::Yes);
        // All that can be are ticked: they are unticked.
        assert_eq!(v.set_many(&files), Ok(0));
        assert!(v.is_empty());
        // One ticked on an older blob is ticked on this one.
        v.0.insert("a".into(), "old".into());
        assert_eq!(v.set_many(&files[..2]), Ok(0));
        assert_eq!(v.tick("a", Some("b1"), false), Tick::Yes);
        // None can be.
        assert_eq!(v.set_many(&files[2..]), Err(NOT_COMMITTED));
    }

    #[test]
    fn only_files_committed_again_since_viewed_get_a_diff_since() {
        let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(a, b)| ((*a).into(), (*b).into()))
                .collect()
        };
        let z = "0000000000000000000000000000000000000000";
        let kept = map(&[
            ("same", "b1"),
            ("moved", "b2"),
            ("dirty", "b3"),
            ("gone", "b4"),
        ]);
        let blobs = map(&[
            ("same", "b1"),
            ("moved", "b9"),
            ("dirty", "b8"),
            ("gone", z),
        ]);
        let dirty = BTreeSet::from(["dirty".to_owned()]);
        assert_eq!(
            since_viewed_files(&kept, &blobs, &dirty),
            [("moved".to_owned(), "b2".to_owned(), "b9".to_owned())]
        );
    }

    #[test]
    fn raw_diff_gives_each_paths_new_blob() {
        let z = "0000000000000000000000000000000000000000";
        let out = format!(
            ":100644 100644 aaa bbb M\0src/a.rs\0\
             :000000 100644 {z} ccc A\0new.rs\0\
             :100644 100644 ddd eee R087\0old.rs\0moved.rs\0\
             :100644 000000 fff {z} D\0gone.rs\0"
        );
        let blobs = parse_raw(out.as_bytes());
        let get = |p: &str| blobs.get(p).map(String::as_str);
        assert_eq!(get("src/a.rs"), Some("bbb"));
        assert_eq!(get("new.rs"), Some("ccc"));
        assert_eq!(get("moved.rs"), Some("eee"));
        assert_eq!(get("old.rs"), None);
        assert_eq!(get("gone.rs"), Some(z));
    }

    #[test]
    fn status_lists_changed_and_untracked_paths() {
        let out = " M src/a.rs\0R  new.rs\0old.rs\0?? notes.md\0";
        let dirty = parse_status(out.as_bytes());
        let all: Vec<&str> = dirty.iter().map(String::as_str).collect();
        assert_eq!(all, ["new.rs", "notes.md", "src/a.rs"]);
    }
}
