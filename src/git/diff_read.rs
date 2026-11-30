//! Diff reads: one read of a checkout's diff, off the event loop, which
//! `Reads` starts, skips when unchanged, or reads again.
//!
//! The repos panel, the worktree and commit diffs and a feature's code
//! review read their diffs this way. One read runs at a time per key (a
//! checkout, a worktree against its target, a feature); one wanted while
//! it runs is read once it is in: the one under way still shows, unless a
//! file was edited from the diff meanwhile (`Reads::edited`). A read whose
//! checkout stands as the last one shown (`Seen`) reads no diff: it comes
//! back `Got::Same`.

use std::collections::HashMap;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::git::Change;

/// Which read a result is of: counts up with each read `Reads` starts.
pub type Ticket = u64;

/// What the worktree diff reads (`crate::git::worktrees::diff`): a
/// worktree against what it merges into, a commit, or a feature's
/// touched repositories.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Worktree(PathBuf, Option<String>),
    Commit(PathBuf, String),
    Feature(String, String),
}

/// The reads under way, by key.
#[derive(Debug)]
pub struct Reads<K> {
    last: Ticket,
    under_way: HashMap<K, Reading>,
}

/// A read under way: its ticket, whether another is wanted once it is in
/// (Git status was read again meanwhile), and whether a file was edited
/// from the diff meanwhile, so that what it read is not to be shown.
#[derive(Debug)]
struct Reading {
    ticket: Ticket,
    again: bool,
    edited: bool,
}

/// What a read thread brings back: what it read, with what it was read
/// from; or that its checkout stands as the last read shown had it.
#[derive(Debug)]
pub enum Got<T> {
    Fresh(Option<Seen>, T),
    Same,
}

/// What to do with a read come back (`Reads::arrived`).
#[derive(Debug, PartialEq)]
pub enum Arrived<T> {
    /// Show it, and keep what it was read from with it; with `again`,
    /// read again after.
    Show(Option<Seen>, T, bool),
    /// What shows still stands; with `again`, read again.
    Unchanged(bool),
    /// Read from before an edit: read again, show the next.
    ReadAgain,
    /// Not the read under way: dropped.
    Stale,
}

impl<K> Default for Reads<K> {
    fn default() -> Self {
        Reads {
            last: 0,
            under_way: HashMap::new(),
        }
    }
}

impl<K: Eq + Hash + Clone> Reads<K> {
    /// A read of `key` is wanted: its ticket to start it with, or none
    /// while one is under way (that one shows, then is read again).
    pub fn want(&mut self, key: &K) -> Option<Ticket> {
        if let Some(reading) = self.under_way.get_mut(key) {
            reading.again = true;
            return None;
        }
        self.last += 1;
        let reading = Reading {
            ticket: self.last,
            again: false,
            edited: false,
        };
        self.under_way.insert(key.clone(), reading);
        Some(self.last)
    }

    /// A file of `key` was edited from the diff: the read under way, if
    /// one is, read from before it, so it is not shown but read again.
    pub fn edited(&mut self, key: &K) {
        if let Some(reading) = self.under_way.get_mut(key) {
            (reading.again, reading.edited) = (true, true);
        }
    }

    /// Whether a read of `key` is under way.
    pub fn busy(&self, key: &K) -> bool {
        self.under_way.contains_key(key)
    }

    /// Read `ticket` of `key` came back with `got`.
    pub fn arrived<T>(&mut self, key: &K, ticket: Ticket, got: Got<T>) -> Arrived<T> {
        if self.under_way.get(key).is_none_or(|r| r.ticket != ticket) {
            return Arrived::Stale;
        }
        let Some(Reading { again, edited, .. }) = self.under_way.remove(key) else {
            return Arrived::Stale;
        };
        match got {
            _ if edited => Arrived::ReadAgain,
            Got::Same => Arrived::Unchanged(again),
            Got::Fresh(seen, read) => Arrived::Show(seen, read, again),
        }
    }
}

/// Run `read` off the event loop, sending what it brings back on `tx`.
pub fn spawn<E: Send + 'static>(
    tx: smithay::reexports::calloop::channel::Sender<E>,
    read: impl FnOnce() -> E + Send + 'static,
) {
    std::thread::spawn(move || {
        let _ = tx.send(read());
    });
}

/// What a checkout's diff was read from: its changed files, what they
/// were read against (a base, the commit checked out, the blobs they were
/// viewed on) and each one's size and time. A read seeing the same as the
/// last one shown reads no diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    changes: Vec<Change>,
    against: Vec<String>,
    files: Vec<Option<(u64, SystemTime)>>,
}

impl Seen {
    /// What the checkout at `root` with `changes` stands as, read against
    /// `against`. None when that can't be told: `root` isn't a checkout's
    /// top, or an untracked folder holds past `WALK_MAX` entries.
    pub fn of(root: &Path, changes: &[Change], against: Vec<String>) -> Option<Seen> {
        if !root.join(".git").exists() {
            return None;
        }
        let mut files = Vec::with_capacity(changes.len());
        for change in changes {
            let path = root.join(&change.path);
            let meta = std::fs::symlink_metadata(&path).ok();
            files.push(match meta {
                Some(meta) if meta.is_dir() => Some(walk_meta(&path)?),
                Some(meta) => meta.modified().ok().map(|at| (meta.len(), at)),
                None => None,
            });
        }
        Some(Seen {
            changes: changes.to_vec(),
            against,
            files,
        })
    }

    /// Whether `now` stands as `last`, the read shown: none of either
    /// can't tell.
    pub fn same(now: Option<&Seen>, last: Option<&Seen>) -> bool {
        now.is_some() && now == last
    }
}

/// Most entries `walk_meta` looks at in one folder before giving up.
const WALK_MAX: usize = 20_000;

/// The size of all under folder `dir` and its newest time, its folders'
/// times too: a file added deep inside changes its own folder's. `None`
/// past `WALK_MAX` entries.
fn walk_meta(dir: &Path) -> Option<(u64, SystemTime)> {
    let at = |meta: &std::fs::Metadata| meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let mut newest = at(&std::fs::symlink_metadata(dir).ok()?);
    let (mut size, mut seen, mut todo) = (0, 0, vec![dir.to_path_buf()]);
    while let Some(folder) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > WALK_MAX {
                return None;
            }
            // Not followed: a link counts as itself.
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                todo.push(entry.path());
            }
            size += meta.len();
            newest = newest.max(at(&meta));
        }
    }
    Some((size, newest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str) -> Change {
        Change {
            path: path.into(),
            orig: None,
            code: 'M',
        }
    }

    #[test]
    fn one_read_at_a_time_and_an_edit_meanwhile_reads_again() {
        let mut reads = Reads::default();
        let first = reads.want(&"a").unwrap();
        assert!(reads.busy(&"a"));
        // Edited while under way: no second read, one after, not shown.
        reads.edited(&"a");
        assert_eq!(reads.want(&"a"), None);
        let got = reads.arrived(&"a", first, Got::Fresh(None, 1));
        assert_eq!(got, Arrived::ReadAgain);
        assert!(!reads.busy(&"a"));
        let second = reads.want(&"a").unwrap();
        assert!(second > first);
        let got = reads.arrived(&"a", second, Got::Fresh(None, 2));
        assert_eq!(got, Arrived::Show(None, 2, false));
        // Edited with none under way: nothing to drop.
        reads.edited(&"a");
        assert!(!reads.busy(&"a"));
        // Other keys go their own way.
        assert!(reads.want(&"b").is_some());
    }

    #[test]
    fn a_read_slower_than_status_rounds_still_shows() {
        let mut reads = Reads::default();
        let mut ticket = reads.want(&"a").unwrap();
        // Git status read again, rounds over, while each read runs: each
        // shows, and the next is read.
        for n in 0..3 {
            assert_eq!(reads.want(&"a"), None);
            assert_eq!(reads.want(&"a"), None);
            let got = reads.arrived(&"a", ticket, Got::Fresh(None, n));
            assert_eq!(got, Arrived::Show(None, n, true));
            ticket = reads.want(&"a").unwrap();
        }
        assert_eq!(reads.want(&"a"), None);
        let got = reads.arrived(&"a", ticket, Got::Same::<()>);
        assert_eq!(got, Arrived::Unchanged(true));
        assert!(!reads.busy(&"a"));
    }

    #[test]
    fn a_read_not_under_way_is_dropped() {
        let mut reads = Reads::default();
        let first = reads.want(&"a").unwrap();
        assert_eq!(
            reads.arrived(&"a", first + 1, Got::Same::<()>),
            Arrived::Stale
        );
        // The one under way still is.
        assert!(reads.busy(&"a"));
        assert_eq!(reads.arrived(&"b", first, Got::Same::<()>), Arrived::Stale);
        assert_eq!(
            reads.arrived(&"a", first, Got::Same::<()>),
            Arrived::Unchanged(false)
        );
        assert_eq!(reads.arrived(&"a", first, Got::Same::<()>), Arrived::Stale);
    }

    #[test]
    fn same_files_stand_and_an_edit_doesnt() {
        let dir = crate::chat::live::tests::TempDir::new();
        let root = dir.path();
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::write(root.join("a.rs"), "one").unwrap();
        let changes = [change("a.rs")];
        let head = || vec!["c0ffee".to_owned()];
        let last = Seen::of(root, &changes, head());
        assert!(last.is_some());
        let now = Seen::of(root, &changes, head());
        assert!(Seen::same(now.as_ref(), last.as_ref()));
        // Another commit checked out, or another file changed: read.
        let moved = Seen::of(root, &changes, vec!["beef".into()]);
        assert!(!Seen::same(moved.as_ref(), last.as_ref()));
        let more = Seen::of(root, &[change("a.rs"), change("b.rs")], head());
        assert!(!Seen::same(more.as_ref(), last.as_ref()));
        // The file edited: its size differs.
        std::fs::write(root.join("a.rs"), "one, two").unwrap();
        let edited = Seen::of(root, &changes, head());
        assert!(!Seen::same(edited.as_ref(), last.as_ref()));
        // No checkout's top: can't tell, so it reads.
        assert_eq!(Seen::of(&root.join("nope"), &changes, head()), None);
        assert!(!Seen::same(None, None));
        // An untracked folder: a file added deep inside counts.
        let changes = [Change {
            path: "new/".into(),
            orig: None,
            code: '?',
        }];
        std::fs::create_dir_all(root.join("new/deep")).unwrap();
        std::fs::write(root.join("new/deep/a"), "a").unwrap();
        let last = Seen::of(root, &changes, head());
        assert!(last.is_some());
        let now = Seen::of(root, &changes, head());
        assert!(Seen::same(now.as_ref(), last.as_ref()));
        std::fs::write(root.join("new/deep/b"), "b").unwrap();
        let added = Seen::of(root, &changes, head());
        assert!(!Seen::same(added.as_ref(), last.as_ref()));
    }
}
