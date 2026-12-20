//! `Gerdr`'s side of features: loading, saving, the AI work kept, work done off the thread.

#[cfg(feature = "desktop")]
mod desktop;

use super::*;

/// Run `work` off the thread, sending what it came to on `tx`. Work `waits`
/// names says each repository's turn it waits for; a feature being made says
/// each worktree it begins.
pub(crate) fn run_off(
    tx: channel::Sender<Done>,
    waits: Option<(String, String, Job)>,
    work: impl FnOnce(channel::Sender<Done>) -> Done + Send + 'static,
) {
    std::thread::spawn(move || {
        // A feature being made says each repository whose worktree it
        // begins, for its Starting page.
        if let Some((project, slug, Job::Create)) = waits.clone() {
            let tx = tx.clone();
            layout::on_repo(Some(Box::new(
                move |repo: &layout::Found, _: &std::path::Path| {
                    let _ = tx.send(Done::Progress {
                        project: project.clone(),
                        slug: slug.clone(),
                        job: Job::Create,
                        what: repo.name.clone(),
                    });
                },
            )));
        }
        // A repository's turn it waits for shows on its row.
        if let Some((project, slug, job)) = waits {
            let tx = tx.clone();
            let say = move |what: &str| {
                let (project, slug) = (project.clone(), slug.clone());
                let what = what.to_owned();
                let _ = tx.send(Done::Waiting {
                    project,
                    slug,
                    job,
                    what,
                });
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
