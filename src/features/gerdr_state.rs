//! `Gerdr`'s side of features: loading, saving, the AI work kept, work done off the thread.

#[cfg(feature = "desktop")]
mod desktop;

use super::*;

/// A side's `Done` (the flow daemon's or a desktop's), which says how work
/// under way goes.
pub(crate) trait Notes: Send + 'static {
    /// Work on feature `slug` waits for `what` ("waiting for a fetch"); ""
    /// once it goes on.
    fn waiting(project: String, slug: String, job: Job, what: String) -> Self;
    /// Work on feature `slug` does `what` now, for the tasks panel.
    fn progress(project: String, slug: String, job: Job, what: String) -> Self;
}

#[cfg(feature = "desktop")]
impl Notes for Done {
    fn waiting(project: String, slug: String, job: Job, what: String) -> Self {
        Done::Waiting {
            project,
            slug,
            job,
            what,
        }
    }

    fn progress(project: String, slug: String, job: Job, what: String) -> Self {
        Done::Progress {
            project,
            slug,
            job,
            what,
        }
    }
}

impl Notes for crate::flow::done::Done {
    fn waiting(project: String, slug: String, job: Job, what: String) -> Self {
        Self::Waiting {
            project,
            slug,
            job,
            what,
        }
    }

    fn progress(project: String, slug: String, job: Job, what: String) -> Self {
        Self::Progress {
            project,
            slug,
            job,
            what,
        }
    }
}

#[cfg(feature = "desktop")]
impl From<crate::ai_work::Report> for Done {
    fn from(report: crate::ai_work::Report) -> Self {
        Done::AiWork(report)
    }
}

impl From<crate::ai_work::Report> for crate::flow::done::Done {
    fn from(report: crate::ai_work::Report) -> Self {
        Self::AiWork(report)
    }
}

/// Run `work` off the thread, sending what it came to on `tx`. Work `waits`
/// names says each repository's turn it waits for; a feature being made says
/// each worktree it begins.
pub(crate) fn run_off<T: Notes>(
    tx: channel::Sender<T>,
    waits: Option<(String, String, Job)>,
    work: impl FnOnce(channel::Sender<T>) -> T + Send + 'static,
) {
    std::thread::spawn(move || {
        // A feature being made says each repository whose worktree it
        // begins, for its Starting page.
        if let Some((project, slug, Job::Create)) = waits.clone() {
            let tx = tx.clone();
            layout::on_repo(Some(Box::new(
                move |repo: &layout::Found, _: &std::path::Path| {
                    let _ = tx.send(T::progress(
                        project.clone(),
                        slug.clone(),
                        Job::Create,
                        repo.name.clone(),
                    ));
                },
            )));
        }
        // A repository's turn it waits for shows on its row.
        if let Some((project, slug, job)) = waits {
            let tx = tx.clone();
            let say = move |what: &str| {
                let (project, slug) = (project.clone(), slug.clone());
                let what = what.to_owned();
                let _ = tx.send(T::waiting(project, slug, job, what));
            };
            crate::git::runner::watch(Some(crate::git::runner::Watch {
                stop: Default::default(),
                say: Box::new(say),
            }));
        }
        // It fails only once the loop is gone: gerdr is quitting, and
        // nothing is left to show the result in.
        let done = work(tx.clone());
        let _ = tx.send(done);
    });
}
