//! The features being made, on disk while they are: what a flow daemon
//! killed in the middle of a start left, for the next one to offer
//! Continue or Discard (see `Engine::resume_starts`).
//!
//! One file per start, `<data>/starting/<project>/<slug>.json`, there from
//! before its work begins until its feature is kept or what it made is
//! taken down. The daemon keeps the start in it; the work off the thread
//! adds each worktree before git makes it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::Done;
use super::starting::Starting;
use crate::feature::{layout, store};

/// The daemon's loop and a start's work both write its file.
static WRITING: Mutex<()> = Mutex::new(());

/// A start, as its file keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub(crate) start: Starting,
    /// The worktrees begun and not taken down: main worktree, folder. Each
    /// is the start's own: `layout::create` saw no such branch nor folder.
    #[serde(default)]
    pub(crate) begun: Vec<(PathBuf, PathBuf)>,
}

/// The starts' files under data folder `root`.
#[derive(Clone, Debug)]
pub(crate) struct StartFiles {
    root: PathBuf,
}

impl StartFiles {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn dir(&self) -> PathBuf {
        self.root.join("starting")
    }

    fn path(&self, project: &str, slug: &str) -> PathBuf {
        self.dir().join(project).join(format!("{slug}.json"))
    }

    /// Keep feature `slug`'s start as `start`, the worktrees it began as
    /// they are.
    pub(crate) fn keep(&self, project: &str, slug: &str, start: &Starting) {
        let _held = WRITING.lock();
        let path = self.path(project, slug);
        let begun = read(&path).map(|k| k.begun).unwrap_or_default();
        let start = start.clone();
        write(&path, &Kept { start, begun });
    }

    /// Change the worktrees feature `slug`'s start began.
    fn begun(&self, project: &str, slug: &str, change: impl FnOnce(&mut Vec<(PathBuf, PathBuf)>)) {
        let _held = WRITING.lock();
        let path = self.path(project, slug);
        if let Some(mut kept) = read(&path) {
            change(&mut kept.begun);
            write(&path, &kept);
        }
    }

    /// Feature `slug`'s start is over: its file goes.
    pub(crate) fn remove(&self, project: &str, slug: &str) {
        let _held = WRITING.lock();
        let path = self.path(project, slug);
        if let Err(err) = std::fs::remove_file(&path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("removing {}: {err}", path.display());
        }
    }

    /// The starts left on disk, by project and slug. One whose feature was
    /// kept after all is over: its file goes.
    pub(crate) fn left(&self) -> Vec<((String, String), Kept)> {
        let mut found = Vec::new();
        for project in names(&self.dir()) {
            for file in names(&self.dir().join(&project)) {
                let Some(slug) = file.strip_suffix(".json") else {
                    continue;
                };
                if self.is_made(&project, slug) {
                    self.remove(&project, slug);
                    continue;
                }
                if let Some(kept) = read(&self.path(&project, slug)) {
                    found.push(((project.clone(), slug.to_owned()), kept));
                }
            }
        }
        found
    }

    /// Whether feature `slug` has a record: its worktrees hold work then.
    fn is_made(&self, project: &str, slug: &str) -> bool {
        store::dir(Some(&self.root), project, slug)
            .join(store::FILE)
            .exists()
    }

    /// Whether feature `slug`'s start has something to take down.
    pub(crate) fn has_left(&self, project: &str, slug: &str) -> bool {
        let _held = WRITING.lock();
        read(&self.path(project, slug)).is_some_and(|k| !k.begun.is_empty())
    }

    /// Take down what feature `slug`'s start began, as its file says, and
    /// say so in it; never a feature's that was kept. Blocks. Whether
    /// nothing of it is left.
    pub(crate) fn take_down(&self, project: &str, slug: &str) -> bool {
        let kept = {
            let _held = WRITING.lock();
            read(&self.path(project, slug))
        };
        let Some(kept) = kept.filter(|k| !k.begun.is_empty()) else {
            return true;
        };
        if self.is_made(project, slug) {
            tracing::warn!("starting {project}/{slug}: made already, nothing is taken down");
            return true;
        }
        let gone = layout::take_down_left(slug, &kept.begun);
        // Kept when some of it stayed, to try again.
        if gone {
            self.begun(project, slug, Vec::clear);
        }
        gone
    }

    /// Run `work` making feature `slug`'s worktrees on this thread: what a
    /// try before left goes first, each worktree is noted before git makes
    /// it, and what a failure left goes. Blocks.
    pub(crate) fn making(&self, project: &str, slug: &str, work: impl FnOnce() -> Done) -> Done {
        self.take_down(project, slug);
        let said = layout::take_on_repo();
        let (files, p, s) = (self.clone(), project.to_owned(), slug.to_owned());
        layout::on_repo(Some(Box::new(move |found, path| {
            files.begun(&p, &s, |b| b.push((found.main.clone(), path.to_owned())));
            if let Some(say) = &said {
                say(found, path);
            }
        })));
        let done = work();
        if matches!(&done, Done::Created { result: Err(_), .. }) {
            self.take_down(project, slug);
        }
        done
    }
}

/// The names in folder `dir`, sorted: none when it isn't there.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn read(path: &Path) -> Option<Kept> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("reading {}: {err}", path.display());
            }
            return None;
        }
    };
    serde_json::from_slice(&text)
        .inspect_err(|err| tracing::warn!("reading {}: {err}", path.display()))
        .ok()
}

fn write(path: &Path, kept: &Kept) {
    let written = (path.parent().map_or(Ok(()), std::fs::create_dir_all))
        .and_then(|()| serde_json::to_vec_pretty(kept).map_err(std::io::Error::other))
        .and_then(|bytes| crate::projects::write_atomic(path, &bytes));
    if let Err(err) = written {
        tracing::warn!("writing {}: {err}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use smithay::reexports::calloop::channel::{Channel, channel};

    use super::*;
    use crate::features::starting::{Act, Then, Work};
    use crate::flow::engine::{Engine, Fake};
    use crate::git::runner::{self, Reach};

    /// A project folder with one repository, and a data folder.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("gerdr-starts-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("app")).unwrap();
            let place = Self(dir);
            place.git(&["init", "-q", "-b", "main"]);
            let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
            let commit = ["commit", "-q", "--allow-empty", "-m", "first"];
            place.git(&[&who[..], &commit[..]].concat());
            place
        }

        fn git(&self, args: &[&str]) {
            runner::run(&self.0.join("app"), args, Reach::Local).unwrap();
        }

        fn files(&self) -> StartFiles {
            StartFiles::new(self.0.join("data"))
        }

        fn work(&self) -> Work {
            Work::Dialog {
                root: layout::find_root(&self.0.join("app"), &[], &[], &[]).unwrap(),
                touched: Vec::new(),
                links: Vec::new(),
            }
        }

        fn worktree(&self) -> bool {
            self.0.join("app/.features/new-thing").exists()
        }

        /// A flow daemon's engine, with what came before it on disk.
        fn daemon(&self) -> (Engine, Channel<Done>) {
            let mut engine = Engine::new(Box::new(Fake::default()));
            let (tx, rx) = channel();
            engine.jobs.done = Some(tx);
            engine.jobs.start_files = Some(self.files());
            engine.resume_starts();
            (engine, rx)
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The work's end, its news before it left out.
    fn end(rx: &Channel<Done>) -> Done {
        for _ in 0..1000 {
            match rx.try_recv() {
                Ok(Done::Progress { .. } | Done::Waiting { .. }) => {}
                Ok(done) => return done,
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        panic!("the work never ended");
    }

    #[test]
    fn a_start_its_daemon_was_killed_in_is_continued_or_discarded_by_the_next() {
        let place = Place::new("cut");
        let (mut engine, rx) = place.daemon();
        let slug = engine
            .make_feature("p", "New thing", (Then::Plain, true), place.work(), None)
            .expect("begun");
        assert!(matches!(end(&rx), Done::Created { result: Ok(_), .. }));
        assert!(place.worktree());
        // Killed before it took that in.
        drop((engine, rx));

        let (mut engine, rx) = place.daemon();
        let s = engine.starting("p", &slug).expect("back");
        assert!(s.cut);
        assert_eq!(s.acts(), [Act::Continue, Act::Discard]);
        // What the last try left goes, and it is made again.
        engine.starting_act("p", &slug, Act::Continue);
        let done = end(&rx);
        assert!(matches!(done, Done::Created { result: Ok(_), .. }),);
        assert!(place.worktree());
        drop((engine, rx));

        let (mut engine, rx) = place.daemon();
        engine.starting_act("p", &slug, Act::Discard);
        // Killed as it was taken down: the next one goes on with that.
        engine.keep_starts();
        assert!(engine.starting("p", &slug).is_some_and(|s| s.stopping));
        end(&rx);
        drop((engine, rx));
        let (mut engine, _rx) = place.daemon();
        assert!(engine.starting("p", &slug).is_none(), "nothing was left");
        engine.drop_starts();
        assert!(!place.worktree());
        assert!(place.files().left().is_empty());
        let branch = ["rev-parse", "--verify", "-q", "feature/new-thing"];
        assert!(runner::run(&place.0.join("app"), &branch, Reach::Local).is_err());
    }

    #[test]
    fn a_feature_kept_before_its_daemon_was_killed_keeps_its_worktrees() {
        let place = Place::new("kept");
        let (mut engine, rx) = place.daemon();
        let then = (Then::Plain, true);
        let slug = (engine.make_feature("p", "New thing", then, place.work(), None)).unwrap();
        end(&rx);
        let files = place.files();
        assert!(files.has_left("p", &slug));
        let dir = store::dir(Some(&place.0.join("data")), "p", &slug);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(store::FILE), "{}").unwrap();
        files.take_down("p", &slug);
        assert!(place.worktree());
        let (engine, _rx) = place.daemon();
        assert!(engine.starting("p", &slug).is_none());
        assert!(!files.path("p", &slug).exists());
    }
}
