//! `Gerdr`'s side of features: loading, saving, the AI work kept, work done off the thread.

#[cfg(feature = "desktop")]
mod desktop;

use super::*;

impl crate::flow::engine::Engine {
    /// Feature `slug` of `project` was saved: what changed since the save
    /// before goes to its AI work. One made since gerdr started is all new.
    pub(crate) fn ai_work_saved(&mut self, project: &str, slug: &str) {
        if !self.ai_work.is_on() {
            return;
        }
        let key = (project.to_owned(), slug.to_owned());
        let feature =
            (self.view.features.all.get(project)).and_then(|fs| fs.iter().find(|f| f.slug == slug));
        let Some(feature) = feature else {
            return;
        };
        let prev = self.ai_work.seen.remove(&key).unwrap_or_default();
        let diffed = ai_work::observe::diff(Some(&prev), feature);
        self.ai_work_keep(feature, diffed.events, diffed.follow);
        self.ai_work.seen.insert(key, diffed.digest);
    }

    /// Feature `slug` of `project` is closed for good, its worktrees gone:
    /// its record and its chats are kept as they are now. Nothing of its
    /// AI work goes with it.
    pub(crate) fn ai_work_close(&self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).filter(|_| self.ai_work.is_on()) else {
            return;
        };
        let mut follow: Vec<Follow> = (ai_work::observe::runs_of(feature))
            .map(|(stage, run)| {
                Follow::Capture(ai_work::observe::chat(feature, stage, run, run.session()))
            })
            .collect();
        follow.push(Follow::Snapshot);
        self.ai_work_keep(feature, Vec::new(), follow);
    }

    /// Append `events` of `feature` to its AI work, and give the thread what
    /// `follow` asks. A failed write is said as a problem, gone once one
    /// works again.
    fn ai_work_keep(
        &self,
        feature: &Feature,
        events: Vec<(Option<u64>, ai_work::Event)>,
        follow: Vec<Follow>,
    ) {
        use ai_work::{Event, Line, thread::Job, write};
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let Some(dir) = self.ai_work.dir(project, slug) else {
            return;
        };
        let now = ai_work::now_ms();
        let append = |event: Event, at: Option<u64>| {
            let line = Line {
                at_ms: at.unwrap_or(now),
                ..Line::now(event)
            };
            write::append(&dir, &line)
        };
        let mut written = Vec::new();
        for (at, mut event) in events {
            if let Event::RunStarted {
                stage, n, prompt, ..
            } = &mut event
            {
                *prompt = keep_prompt(&dir, feature, *stage, *n);
            }
            written.push(append(event, at));
        }
        let data = store::dir(None, project, slug);
        let (p, s) = (project.to_owned(), slug.to_owned());
        for follow in follow {
            match follow {
                Follow::Capture(mut chat) => {
                    let there = match chat.machine.as_deref() {
                        Some(id) => match self.machines.archive_reach(id) {
                            Some(there) => {
                                // Found there by its folders as that machine has them.
                                if let Some(paths) = self.machine_paths(id, Some(feature), None) {
                                    chat.folders =
                                        chat.folders.iter().map(|f| paths.map(f)).collect();
                                }
                                Some(there)
                            }
                            // Its chat stays there: it is kept once watched again.
                            None => {
                                tracing::info!(
                                    "{project}/{slug}: {}'s chat isn't kept now: its machine can't be reached",
                                    chat.stage.label()
                                );
                                continue;
                            }
                        },
                        None => None,
                    };
                    self.ai_work.send(Job::Capture {
                        project: p.clone(),
                        slug: s.clone(),
                        chat,
                        there,
                    });
                }
                Follow::Outputs { files, reason } => self.ai_work.send(Job::Outputs {
                    project: p.clone(),
                    slug: s.clone(),
                    files: (files.into_iter())
                        .map(|name| {
                            let path = data.join(&name);
                            (name, path)
                        })
                        .collect(),
                    reason,
                }),
                Follow::SetupSlice { run } => self.ai_work.send(Job::SetupSlice {
                    project: p.clone(),
                    slug: s.clone(),
                    run,
                    log: feature::setup::log_path(&data),
                }),
                Follow::Snapshot => written.push(
                    snapshot(&dir, feature)
                        .and_then(|record| append(Event::Snapshot { record }, None)),
                ),
                Follow::Watch => self.ai_work.send(Job::Watch {
                    chats: self.view.features.ai_work_chats(),
                }),
            }
        }
        let wrote = written.iter().any(Result::is_ok);
        // Each feature's own: one that keeps failing keeps its problem.
        let at = format!("{p}/{s}");
        match written.into_iter().find_map(Result::err) {
            Some(err) => crate::problems::report_at(
                "ai-work",
                &at,
                format!(
                    "Couldn't keep the AI work of \u{201c}{}\u{201d}: {err}",
                    feature.title
                ),
            ),
            None if wrote => crate::problems::clear_at("ai-work", &at),
            None => {}
        }
        if wrote {
            self.ai_work.send(Job::Index {
                project: p,
                slug: s,
            });
        }
    }

    /// Run `work` off the thread, its result sent back as a `Done`; `busy`
    /// shows in the tasks panel meanwhile.
    pub(crate) fn feature_work(
        &mut self,
        busy: Option<Busy>,
        work: impl FnOnce(channel::Sender<Done>) -> Done + Send + 'static,
    ) {
        let Some(tx) = self.feature_sender() else {
            return;
        };
        if let Some(b) = &busy {
            let key = (b.project.clone(), b.slug.clone(), b.job);
            self.jobs
                .running
                .since
                .entry(key)
                .or_insert_with(Instant::now);
        }
        let waits = (busy.as_ref()).map(|b| (b.project.clone(), b.slug.clone(), b.job));
        self.jobs.running.busy.extend(busy);
        self.publish();
        run_off(tx, waits, work);
    }
}

impl crate::flow::engine::Engine {
    /// What the flow daemon does with a thread's result: the flow's own
    /// work (code checks, probes, code graphs, waits) is taken, and the
    /// project it was for answered; another's comes back.
    pub(crate) fn daemon_done(&mut self, done: Done) -> Result<String, Box<Done>> {
        match done {
            Done::Checked {
                project,
                slug,
                stage,
                n,
                stamp,
                result,
            } => {
                self.code_checked(&project, &slug, stage, n, stamp, result);
                Ok(project)
            }
            Done::Probed {
                project,
                slug,
                probe,
            } => {
                self.feature_probed(&project, &slug, *probe);
                Ok(project)
            }
            Done::Created {
                project,
                title,
                slug,
                root,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Create);
                self.feature_made(project.clone(), title, slug, root, result);
                Ok(project)
            }
            Done::IssueTaken {
                project,
                slug,
                from,
                issue,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Create);
                self.issue_taken(&project, &slug, from, *issue, result);
                Ok(project)
            }
            Done::Shipped {
                project,
                slug,
                patch,
                squash,
                message,
                pushed,
                result,
                ran,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                let squash = (squash, message);
                self.feature_shipped(&project, &slug, patch, squash, pushed, ran, result);
                Ok(project)
            }
            Done::Squashed {
                project,
                slug,
                squash,
                message,
                done,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.feature_squashed(&project, &slug, (squash, message), done);
                Ok(project)
            }
            Done::ConflictsBegun {
                project,
                slug,
                planning,
                begun,
                failed,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.conflicts_begun(&project, &slug, planning, begun, failed);
                Ok(project)
            }
            Done::ResolvingStopped {
                project,
                slug,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.resolving_stopped(&project, &slug, result);
                Ok(project)
            }
            Done::WorktreesRestored {
                project,
                slug,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Remove);
                self.worktrees_restored(&project, &slug, result);
                Ok(project)
            }
            Done::ReposRemoved {
                project,
                slug,
                to_context,
                results,
            } => {
                self.unbusy(&project, &slug, Job::RemoveRepos);
                self.feature_repos_removed(&project, &slug, to_context, results);
                Ok(project)
            }
            Done::Touched {
                project,
                slug,
                repo,
                result,
            } => {
                self.jobs.running.busy.retain(|b| {
                    !(b.project == project && b.slug == slug && b.repo.as_ref() == Some(&repo))
                });
                self.jobs.running.forget_ended();
                self.publish();
                self.feature_touched(&project, &slug, &repo, result);
                Ok(project)
            }
            Done::ReviewAdded {
                project,
                slug,
                drops,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Link);
                self.review_added(&project, &slug, drops, result);
                Ok(project)
            }
            Done::PrReview {
                project,
                slug,
                numbers,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Create);
                self.pr_review_made(project.clone(), slug, numbers, result);
                Ok(project)
            }
            Done::ReviewPosted {
                project,
                slug,
                results,
            } => {
                self.review_posted(&project, &slug, results);
                Ok(project)
            }
            Done::PrPushed {
                project,
                slug,
                results,
            } => {
                self.pr_pushed(&project, &slug, results);
                Ok(project)
            }
            Done::Linked {
                project,
                slug,
                names,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Link);
                self.feature_linked(&project, &slug, &names, result);
                Ok(project)
            }
            Done::PrRead { reads } => {
                self.pr_reviews_read(reads);
                Ok(String::new())
            }
            Done::PrMoved {
                project,
                slug,
                results,
            } => {
                self.pr_head_moved(&project, &slug, results);
                Ok(project)
            }
            Done::BaseUpdated {
                project,
                slug,
                results,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.base_updated(&project, &slug, results);
                Ok(project)
            }
            Done::BasePulled {
                project,
                slug,
                repo,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.base_pulled(&project, &slug, &repo, result);
                Ok(project)
            }
            Done::ShipUndone {
                project,
                slug,
                undone,
                failed,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.out.push(crate::flow::engine::Effect::RefreshGit);
                self.ship_undone(&project, &slug, undone, failed);
                Ok(project)
            }
            Done::MemoryKept {
                project,
                slug,
                result,
            } => {
                self.memory_kept(&project, &slug, result);
                Ok(project)
            }
            Done::ShippedLosses {
                project,
                slug,
                losses,
            } => {
                self.unbusy(&project, &slug, Job::Losses);
                self.shipped_losses(&project, &slug, losses);
                Ok(project)
            }
            Done::Removed {
                project,
                slug,
                abandon,
                result,
                heads,
                tabs,
                cleanup,
                sandbox_ran,
            } => {
                self.unbusy(&project, &slug, Job::Remove);
                let kept = (heads, tabs, sandbox_ran);
                self.feature_removed(&project, &slug, abandon, result, kept, cleanup);
                Ok(project)
            }
            Done::GivenBack { key, result } => {
                self.given_back(&key, result);
                Ok(String::new())
            }
            Done::Undone { project, slug, all } => {
                self.starting_undone(&project, &slug, all);
                Ok(project)
            }
            Done::Graphed {
                project,
                slug,
                title,
                built,
            } => {
                self.feature_graphs_built(&project, &slug, &title, built);
                Ok(project)
            }
            Done::Waiting {
                project,
                slug,
                job,
                what,
            } => {
                if job == Job::Create {
                    self.starting_waits(&project, &slug, what.clone());
                }
                self.jobs.running.waits(project.clone(), slug, job, what);
                self.publish();
                Ok(project)
            }
            Done::Progress {
                project,
                slug,
                job,
                what,
            } => {
                match job {
                    Job::Create => self.starting_repo(&project, &slug, &what),
                    _ => {
                        let busy = (self.jobs.running.busy.iter_mut())
                            .find(|b| b.project == project && b.slug == slug && b.job == job);
                        if let Some(busy) = busy {
                            busy.what = what;
                        }
                        self.publish();
                    }
                }
                Ok(project)
            }
            Done::Read {
                project,
                slug,
                stage,
                result,
            } => {
                self.unbusy(&project, &slug, Job::Read);
                self.feature_read(&project, &slug, stage, result);
                Ok(project)
            }
            Done::ReviewScope {
                project,
                slug,
                title,
                n,
                result,
            } => {
                self.review_scope(&project, &slug, &title, n, result);
                Ok(project)
            }
            Done::PlanReviewBaseline {
                project,
                slug,
                result,
            } => {
                self.plan_review_baseline(&project, &slug, result);
                Ok(project)
            }
            Done::BasesPushed {
                project,
                slug,
                results,
                finishing,
            } => {
                self.unbusy(&project, &slug, Job::Ship);
                self.bases_pushed(&project, &slug, results, finishing);
                Ok(project)
            }
            Done::SetUp {
                project,
                slug,
                report,
            } => {
                self.unbusy(&project, &slug, Job::Setup);
                self.setup_done(&project, &slug, report);
                Ok(project)
            }
            Done::Verified {
                project,
                slug,
                n,
                evidence,
            } => {
                self.unbusy(&project, &slug, Job::Verify);
                self.verify_done(&project, &slug, n, evidence);
                Ok(project)
            }
            Done::ChecksBegun {
                project,
                slug,
                n,
                begun,
            } => {
                self.checks_begun(&project, &slug, n, begun);
                Ok(project)
            }
            Done::ChecksOpened {
                project,
                slug,
                n,
                panes,
            } => {
                self.checks_opened(&project, &slug, n, panes);
                Ok(project)
            }
            Done::SetupPane {
                project,
                slug,
                pane,
            } => {
                let run = self
                    .feature_mut(&project, &slug)
                    .and_then(|f| f.setup.as_mut());
                if let Some(run) = run {
                    run.pane = Some(pane);
                    self.save_feature(&project, &slug);
                }
                Ok(project)
            }
            Done::CheckEnded {
                project,
                slug,
                n,
                index,
                outcome,
            } => {
                self.check_ended(&project, &slug, n, index, outcome);
                Ok(project)
            }
            Done::CheckTurn {
                project,
                slug,
                n,
                index,
                turn,
            } => {
                self.check_turn(&project, &slug, n, index, turn);
                Ok(project)
            }
            Done::HandBack {
                project,
                slug,
                result,
            } => {
                self.handed_back(&project, &slug, result);
                Ok(project)
            }
            Done::SandboxAsked {
                project,
                slug,
                result,
            } => {
                self.sandbox_asked(&project, &slug, result);
                Ok(project)
            }
            // A stop asked here, or by another machine.
            Done::SandboxStopped {
                project,
                slug,
                what,
                result,
            } => {
                let key = (project.clone(), slug.clone());
                match self.jobs.build.sandbox_stops.contains_key(&key) {
                    true => {
                        self.unbusy(&project, &slug, Job::Sandbox);
                        self.sandbox_stopped(&project, &slug, what, result);
                    }
                    false => self.sandbox_stopped_afar(&project, &slug, what, result),
                }
                Ok(project)
            }
            Done::Sandbox {
                project,
                slug,
                run,
                stopped,
                opened,
            } => {
                self.unbusy(&project, &slug, Job::Sandbox);
                self.sandbox_started(&project, &slug, run, stopped, opened);
                Ok(project)
            }
            Done::SandboxShellThere {
                project,
                slug,
                result,
            } => {
                self.sandbox_shell_there(&project, &slug, result);
                Ok(project)
            }
            // What came of bringing a feature's AI work from the machine it left.
            Done::AiWork(crate::ai_work::Report::PullEnded { project, slug }) => {
                self.ai_work.pulls.remove(&(project.clone(), slug));
                Ok(project)
            }
            Done::AiWork(crate::ai_work::Report::NotBrought { title, from, why }) => {
                self.show_warning(format!(
                    "The AI work of \u{201c}{title}\u{201d} stays on {from}: {why}"
                ));
                Ok(String::new())
            }
            // What its thread did with what the daemon kept: no one to show it.
            Done::AiWork(
                crate::ai_work::Report::Worked { .. } | crate::ai_work::Report::Indexed { .. },
            ) => Ok(String::new()),
            Done::AiWork(crate::ai_work::Report::Failed { at, what, why }) => {
                tracing::warn!("ai-work: {at}: {what}: {why}");
                Ok(String::new())
            }
            Done::CiRerun {
                project,
                slug,
                number,
                ran,
                failed,
            } => {
                self.ci_rerun(&project, &slug, number, ran, failed);
                Ok(project)
            }
            other => Err(Box::new(other)),
        }
    }
}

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
