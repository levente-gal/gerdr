//! The flow daemon's GitHub rounds (ADR 0033): when each project's GitHub
//! state is read (`Rounds`), and what a round reads (`read`). The engine's
//! view holds what the last round of each project read (`View::github`).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Instant,
};

use crate::{
    feature::{self, Feature, ShipStep, ship},
    github::{
        ci::{self, RepoCi},
        state::{
            self, AFTER_PUSH, EVERY, FeatureGithub, GATHER, GithubState, PENDING_FOR, PULLS_FOR,
        },
    },
    inbox::issues::{self, GhRepo, IssuesRead},
};

/// When each project's rounds run: every `EVERY` while a client shows it or
/// its CI runs, and soon after something asks for one. One runs per project
/// at a time, with at most one more queued.
#[derive(Default)]
pub(crate) struct Rounds {
    projects: BTreeMap<String, Polled>,
    /// The states sent so far, for their versions.
    n: u64,
}

/// How a project's rounds stand.
#[derive(Default)]
struct Polled {
    /// A round asked for starts then, once its triggers were gathered.
    next: Option<Instant>,
    /// The one more round a push brings.
    after_push: Option<Instant>,
    running: bool,
    /// Another is wanted once the one running ends.
    queued: bool,
    /// When its last round ended.
    ended: Option<Instant>,
    /// When a round last changed its state, or one was asked for: a project
    /// no client shows is polled only `PENDING_FOR` past it.
    stirred: Option<Instant>,
    /// The workspace folders its last round started with.
    asked: BTreeSet<PathBuf>,
    /// The shared git folders of the repositories its last round read.
    commons: BTreeSet<PathBuf>,
    /// When a client last asked for its open pull requests: rounds read
    /// them `PULLS_FOR` past it.
    pulls_asked: Option<Instant>,
    /// A client asked for a round: the next to start sends its state even
    /// unchanged, for the client waits for one read since it asked.
    answer: bool,
    /// The round running answers a client (`answer`).
    answering: bool,
}

impl Rounds {
    /// Read project `project` soon, once `GATHER` gathered what else asks;
    /// after a push (`pushed`), once more `AFTER_PUSH` on.
    pub(crate) fn ask(&mut self, project: &str, pushed: bool, now: Instant) {
        let p = self.projects.entry(project.to_owned()).or_default();
        let at = now + GATHER;
        p.next = Some(p.next.map_or(at, |next| next.min(at)));
        if pushed {
            p.after_push = Some(now + AFTER_PUSH);
        }
        p.stirred = Some(now);
    }

    /// A client asked for a round of project `project` (`ask`), and with
    /// `pulls` for its open pull requests: its state goes to the clients
    /// once read, changed or not.
    pub(crate) fn client_asked(&mut self, project: &str, pulls: bool, now: Instant) {
        self.ask(project, false, now);
        let p = self.projects.entry(project.to_owned()).or_default();
        p.answer = true;
        if pulls {
            p.pulls_asked = Some(now);
        }
    }

    /// Whether a round of project `project` starting `now` reads its open
    /// pull requests: a client asked for them within `PULLS_FOR`.
    pub(crate) fn wants_pulls(&self, project: &str, now: Instant) -> bool {
        (self.projects.get(project).and_then(|p| p.pulls_asked))
            .is_some_and(|at| now.duration_since(at) < PULLS_FOR)
    }

    /// Whether project `project`'s round running answers a client: its
    /// state goes out even unchanged.
    pub(crate) fn answers(&self, project: &str) -> bool {
        self.projects.get(project).is_some_and(|p| p.answering)
    }

    /// A round runs, or one is asked for, or a project is polled for its
    /// running CI (`running`) though no client shows it.
    pub(crate) fn busy(&self, now: Instant, running: impl Fn(&str) -> bool) -> bool {
        self.projects.iter().any(|(project, p)| {
            let lately = p
                .stirred
                .is_some_and(|at| now.duration_since(at) < PENDING_FOR);
            p.running || p.next.is_some() || p.after_push.is_some() || (lately && running(project))
        })
    }

    /// The projects whose round starts now, marked running: those asked
    /// for, and those polled whose last round is `EVERY` old. Polled are
    /// the `shown` projects, and those whose CI still runs (`running`) that
    /// changed within `PENDING_FOR`. One `paused` for the rate limit waits.
    pub(crate) fn due(
        &mut self,
        now: Instant,
        shown: &BTreeSet<String>,
        running: impl Fn(&str) -> bool,
        paused: impl Fn(&str) -> bool,
    ) -> Vec<String> {
        for project in shown {
            self.projects.entry(project.clone()).or_default();
        }
        let mut start = Vec::new();
        for (project, p) in &mut self.projects {
            let lately = p
                .stirred
                .is_some_and(|at| now.duration_since(at) < PENDING_FOR);
            let polled = shown.contains(project) || (lately && running(project));
            let every =
                polled && !p.running && p.ended.is_none_or(|at| now.duration_since(at) >= EVERY);
            let reached = |at: Option<Instant>| at.is_some_and(|at| now >= at);
            let (next, after_push) = (reached(p.next), reached(p.after_push));
            if !(every || next || after_push) || paused(project) {
                continue;
            }
            if next {
                p.next = None;
            }
            if after_push {
                p.after_push = None;
            }
            match p.running {
                true => p.queued = true,
                false => {
                    p.running = true;
                    // What was asked before it starts, it reads.
                    p.next = None;
                    p.answering = std::mem::take(&mut p.answer);
                    start.push(project.clone());
                }
            }
        }
        start
    }

    /// Project `project`'s round started, with its workspaces in `dirs`.
    pub(crate) fn started(&mut self, project: &str, dirs: BTreeSet<PathBuf>) {
        self.projects.entry(project.to_owned()).or_default().asked = dirs;
    }

    /// Project `project`'s round ended, having `changed` its state, its
    /// repositories' shared git folders `commons`: one queued starts next.
    pub(crate) fn ended(
        &mut self,
        project: &str,
        now: Instant,
        changed: bool,
        commons: BTreeSet<PathBuf>,
    ) {
        let p = self.projects.entry(project.to_owned()).or_default();
        p.running = false;
        p.ended = Some(now);
        if !commons.is_empty() {
            p.commons = commons;
        }
        if changed {
            p.stirred = Some(now);
        }
        if std::mem::take(&mut p.queued) {
            p.next = Some(now);
        }
    }

    /// Whether project `project`'s workspaces are others than its last
    /// round read (`dirs`): one opened may be of another repository.
    pub(crate) fn dirs_changed(&self, project: &str, dirs: &BTreeSet<PathBuf>) -> bool {
        (self.projects.get(project))
            .is_some_and(|p| !p.running && p.ended.is_some() && p.asked != *dirs)
    }

    /// Whether project `project`'s last round read a repository whose
    /// shared git folder is `common`.
    pub(crate) fn holds(&self, project: &str, common: &Path) -> bool {
        (self.projects.get(project)).is_some_and(|p| p.commons.contains(common))
    }

    /// The version of a state that changed, of daemon `boot`.
    pub(crate) fn version(&mut self, boot: u64) -> super::Version {
        self.n += 1;
        super::Version { boot, n: self.n }
    }
}

/// Whether folder `dir` is in one of `dirs`; an empty one (a workspace with
/// no folder) holds none.
fn over<'a>(dirs: impl IntoIterator<Item = &'a Path>, dir: &Path) -> bool {
    (dirs.into_iter()).any(|d| !d.as_os_str().is_empty() && dir.starts_with(d))
}

/// What a round of a project reads, taken under the daemon's lock.
pub(crate) struct Ask {
    pub project: String,
    /// Its workspaces' folders: its CI card is of their repositories.
    pub dirs: Vec<PathBuf>,
    /// Its record: its repositories' open pull requests, its tickets, its
    /// team.
    pub record: Option<crate::projects::Project>,
    /// Its features written here that opened a pull request or pushed a
    /// base lately (`shipped`).
    pub features: Vec<Feature>,
    /// Its reviews' pull requests (`Features::reviews_asked`).
    pub reviews: Vec<crate::features::pr::watch::Asked>,
    pub linear: Option<crate::config::Linear>,
    /// Its repositories' open pull requests are read (`Rounds::wants_pulls`);
    /// else they stay as last read.
    pub pulls: bool,
    /// Its state as last read: what fails to read now keeps it.
    pub old: GithubState,
}

/// What a round came to.
pub(crate) struct Round {
    pub project: String,
    pub state: GithubState,
    /// How its reviews' pull requests stand (`Engine::pr_reviews_read`).
    pub reviews: Vec<(String, String, String, Result<feature::pr::Remote, String>)>,
    /// The shared git folders of the repositories read.
    pub commons: BTreeSet<PathBuf>,
    /// The CI that finished since the last round: a notice each.
    pub news: Vec<ci::CiNews>,
}

/// Whether feature `f`'s GitHub state is read: written here, open or
/// shipping more, with a pull request opened or a base pushed lately.
/// Some CI of project `project` still runs, as `view` has it: its GitHub
/// state's, or a review's checks.
fn running(view: &crate::flow::view::View, project: &str) -> bool {
    view.github(project).is_some_and(GithubState::running) || view.features.reviews_running(project)
}

pub(crate) fn shipped(f: &Feature, now: u64) -> bool {
    f.writer.is_none()
        && (f.status == feature::Status::Open || f.ships_more())
        && (opened_pr(f) || !ship::base_pushes(f, now).is_empty())
}

/// Whether shipping `f` opened a pull request.
fn opened_pr(f: &Feature) -> bool {
    f.ships() && (f.ship_log().iter()).any(|d| d.step == ShipStep::OpenPr)
}

/// A folder's repository: its root, its shared git folder, and its GitHub
/// host and `owner/repo` if GitHub hosts it.
type Found = (PathBuf, PathBuf, Option<(String, String)>);

/// The repository folder `dir` is in, if it is in one. Why it isn't is
/// logged, as a warning once per change unless it isn't a repository.
fn repository(dir: &Path) -> Option<Found> {
    static FAILED: std::sync::Mutex<BTreeMap<PathBuf, String>> =
        std::sync::Mutex::new(BTreeMap::new());
    let args = [
        "rev-parse",
        "--path-format=absolute",
        "--show-toplevel",
        "--git-common-dir",
    ];
    let read = crate::git::runner::run(dir, &args, crate::git::runner::Reach::Read);
    let mut failed = FAILED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let out = match read {
        Ok(out) => {
            failed.remove(dir);
            out
        }
        Err(err) if err.why.contains("not a git repository") => {
            tracing::debug!("github: {} isn't in a repository", dir.display());
            return None;
        }
        Err(err) => {
            if failed.insert(dir.to_owned(), err.why.clone()).as_ref() != Some(&err.why) {
                tracing::warn!(
                    "github: reading the repository of {}: {}",
                    dir.display(),
                    err.why
                );
            }
            return None;
        }
    };
    drop(failed);
    let mut lines = out.lines();
    let root = PathBuf::from(lines.next()?);
    let common = PathBuf::from(lines.next()?);
    // As `runner::common_dir` has it, so both name a repository alike.
    let common = crate::sys::fs::canonical(&common).unwrap_or(common);
    let github = (crate::git::web_url(&root).as_deref()).and_then(ci::github_repository);
    Some((root, common, github))
}

/// What a thread of a scope came to; its panic goes on.
fn joined<T>(thread: std::thread::ScopedJoinHandle<'_, T>) -> T {
    (thread.join()).unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// `read(ask)`; if it panics, a round that changes nothing: `ask`'s old
/// state kept, so the project's rounds go on.
fn read_or_keep(ask: Ask, read: impl FnOnce(Ask) -> Round) -> Round {
    let (project, old) = (ask.project.clone(), ask.old.clone());
    let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(ask)));
    read.unwrap_or_else(|_| {
        tracing::warn!("github: {project}'s round panicked, its state stays as it was");
        Round {
            project,
            state: old,
            reviews: Vec::new(),
            commons: BTreeSet::new(),
            news: Vec::new(),
        }
    })
}

/// Read what `ask` asks, blocking: every `gh` call side by side, each
/// GitHub repository once however many roots are of it.
pub(crate) fn read(ask: Ask) -> Round {
    let now = crate::sys::clock::now_secs();
    let mut found: Vec<Found> = std::thread::scope(|scope| {
        let reads: Vec<_> = (ask.dirs.iter())
            .map(|dir| scope.spawn(move || repository(dir)))
            .collect();
        (reads.into_iter())
            .filter_map(|r| r.join().ok().flatten())
            .collect()
    });
    found.sort();
    found.dedup_by(|a, b| a.0 == b.0);
    // Each GitHub repository, by key, with the roots of it.
    let mut repos: BTreeMap<String, (String, String, Vec<PathBuf>)> = BTreeMap::new();
    for (root, _, github) in &found {
        if let Some((host, slug)) = github {
            let repo = repos.entry(ci::key(host, slug));
            let repo = repo.or_insert_with(|| (host.clone(), slug.clone(), Vec::new()));
            repo.2.push(root.clone());
        }
    }
    let gh_repos: Vec<GhRepo> = (repos.values())
        .map(|(host, slug, roots)| GhRepo {
            root: roots[0].clone(),
            host: host.clone(),
            slug: slug.clone(),
        })
        .collect();
    let mains: Vec<PathBuf> = (ask.record.as_ref())
        .filter(|_| ask.pulls)
        .and_then(|p| crate::features::project_root(p).ok())
        .map(|root| root.repos.into_iter().map(|r| r.main).collect())
        .unwrap_or_default();
    let tickets = (ask.record.as_ref()).map_or_else(Vec::new, |p| p.tickets.clone());
    let home = (ask.record.as_ref())
        .and_then(crate::projects::home::of)
        .map(|home| crate::projects::home::team_dir(&home));
    let team = home
        .as_ref()
        .is_some_and(|h| h.join(crate::projects::team::FILE).is_file());
    // Read now: a pull request watched a moment ago asks for a round.
    let watched = &crate::projects::Store::load().0.ci_watched;
    let (cis, pulls, prs, reviews, issues) = std::thread::scope(|scope| {
        let cis: Vec<_> = (repos.iter())
            .map(|(key, (_, _, roots))| {
                (
                    key,
                    roots,
                    scope.spawn(move || ci::fetch(&roots[0], watched)),
                )
            })
            .collect();
        let pulls: Vec<_> = (mains.iter())
            .map(|main| {
                let key = (crate::git::web_url(main).as_deref())
                    .and_then(ci::github_repository)
                    .map(|(host, slug)| ci::key(&host, &slug));
                // One not on GitHub isn't asked.
                let read = (key.is_some())
                    .then(|| scope.spawn(move || feature::pr::open_pulls(main, None)));
                (main, key, read)
            })
            .collect();
        let prs: Vec<_> = (ask.features.iter())
            .map(|f| {
                scope.spawn(move || {
                    let prs = match opened_pr(f) {
                        true => ship::read_prs(f, "gh"),
                        false => BTreeMap::new(),
                    };
                    let base_ci = ship::read_base_ci(f, now);
                    (f.slug.clone(), FeatureGithub { prs, base_ci })
                })
            })
            .collect();
        let project = &ask.project;
        let reviews: Vec<_> = (ask.reviews.iter())
            .map(|(slug, dir, pull)| {
                scope.spawn(move || {
                    let read = feature::pr::read_remote(dir, pull, now);
                    (project.clone(), slug.clone(), pull.repo.clone(), read)
                })
            })
            .collect();
        let none = gh_repos.is_empty() && tickets.is_empty() && ask.linear.is_none() && !team;
        let issues = scope.spawn(move || match none {
            true => (IssuesRead::default(), Vec::new()),
            false => issues::read_told(gh_repos, tickets, ask.linear.clone(), home),
        });
        (
            (cis.into_iter())
                .map(|(key, roots, t)| (key, roots, joined(t)))
                .collect::<Vec<_>>(),
            (pulls.into_iter())
                .map(|(main, key, t)| (main, key, t.map(joined)))
                .collect::<Vec<_>>(),
            prs.into_iter().map(joined).collect::<Vec<_>>(),
            reviews.into_iter().map(joined).collect::<Vec<_>>(),
            joined(issues),
        )
    });
    let old = &ask.old;
    let mut new = GithubState {
        at: now,
        pulls: match ask.pulls {
            true => BTreeMap::new(),
            false => old.pulls.clone(),
        },
        ..Default::default()
    };
    // What failed, for GitHub's rate limit.
    let mut failed: Vec<String> = Vec::new();
    for (key, roots, read) in &cis {
        if let Err(why) = read {
            failed.push(why.clone());
            if why != ci::NOT_GITHUB {
                let name = roots[0].file_name().unwrap_or(roots[0].as_os_str());
                let name = name.to_string_lossy();
                let text = format!("Couldn't read the CI of {name}: {why}");
                new.problems.insert((*key).clone(), text);
            }
        }
        for root in *roots {
            let repo = match read {
                Ok(repo) => Some(repo.clone()),
                Err(why) => ci::unread(root, old.ci.get(root).cloned(), why.clone()),
            };
            new.ci.extend(repo.map(|repo| (root.clone(), repo)));
        }
    }
    for (main, key, read) in pulls {
        let (Some(key), Some(read)) = (key, read) else {
            new.pulls
                .insert(main.clone(), Err(feature::pr::NOT_ON_GITHUB.to_owned()));
            continue;
        };
        let read = match read {
            Ok(pulls) => Ok(pulls),
            Err(why) => {
                failed.push(why.clone());
                let name = main
                    .file_name()
                    .unwrap_or(main.as_os_str())
                    .to_string_lossy();
                let text = format!("Couldn't read the pull requests of {name}: {why}");
                new.problems.entry(key).or_insert(text);
                match old.pulls.get(main) {
                    Some(Ok(kept)) => Ok(kept.clone()),
                    _ => Err(why),
                }
            }
        };
        new.pulls.insert(main.clone(), read);
    }
    for (slug, mut read) in prs {
        let was = old.features.get(&slug);
        for (key, pr) in &mut read.prs {
            let Err(why) = pr else { continue };
            failed.push(why.clone());
            if let Some(Ok(kept)) = was.and_then(|w| w.prs.get(key)) {
                *pr = Ok(kept.clone());
            }
        }
        for (key, base) in &mut read.base_ci {
            let Err(why) = &base.checks else { continue };
            failed.push(why.clone());
            let kept = (was.and_then(|w| w.base_ci.get(key))).filter(|k| k.sha == base.sha);
            if let Some(kept) = kept.filter(|k| k.checks.is_ok()) {
                *base = kept.clone();
            }
        }
        if !read.prs.is_empty() || !read.base_ci.is_empty() {
            new.features.insert(slug, read);
        }
    }
    for (.., read) in &reviews {
        if let Err(why) = read {
            failed.push(why.clone());
        }
    }
    let (mut read, told) = issues;
    keep_issues(&mut read, &old.issues, &mut failed);
    new.issues = read;
    for (source, texts) in told {
        if !texts.is_empty() {
            new.problems.insert(source.to_owned(), texts.join("\n"));
        }
    }
    if failed.iter().any(|why| state::rate_limited(why)) {
        let dir = found
            .first()
            .map_or(Path::new("/"), |(root, ..)| root.as_path());
        let reply = ci::gh_text(dir, &["api", "rate_limit"]).unwrap_or_else(|why| {
            tracing::warn!("github: reading the rate limit: {why}");
            String::new()
        });
        let until = state::back_at(&reply, now);
        tracing::warn!("github: the rate limit ran out, reading again at {until}");
        new.paused_until = Some(until);
        // What else failed is likely its doing: the one problem clients show.
        let words = state::rate_limit_words(until);
        new.problems = BTreeMap::from([(state::RATE_LIMIT.to_owned(), words)]);
    }
    let news = news(old, &new, &ask.features);
    Round {
        project: ask.project,
        state: new,
        reviews,
        commons: found.into_iter().map(|(_, common, _)| common).collect(),
        news,
    }
}

/// A source of `read` that failed keeps what `old` read of it; why a GitHub
/// one failed goes to `failed`, for GitHub's rate limit (not Linear's or
/// the team's).
fn keep_issues(read: &mut IssuesRead, old: &IssuesRead, failed: &mut Vec<String>) {
    type Issues = Result<Vec<issues::Issue>, String>;
    let keep =
        |list: &mut Vec<(String, Issues)>, old: &[(String, Issues)], failed: &mut Vec<String>| {
            for (key, read) in list {
                let Err(why) = read else { continue };
                failed.push(why.clone());
                if let Some((_, Ok(kept))) = old.iter().find(|(k, _)| k == key) {
                    *read = Ok(kept.clone());
                }
            }
        };
    keep(&mut read.github, &old.github, failed);
    keep(&mut read.tickets, &old.tickets, failed);
    for (now, was) in [
        (&mut read.linear, &old.linear),
        (&mut read.ready, &old.ready),
    ] {
        if let Some(Err(_)) = now
            && let Some(Ok(kept)) = was
        {
            *now = Some(Ok(kept.clone()));
        }
    }
}

/// What CI finished between `old` and `new`: the rows of the CI card that
/// ran and now passed or failed (`ci::ci_news`), and the pull requests of
/// `features` whose running checks ended, but those the card has a row of.
fn news(old: &GithubState, new: &GithubState, features: &[Feature]) -> Vec<ci::CiNews> {
    let each = |state: &GithubState| -> Vec<RepoCi> {
        let mut repos: Vec<RepoCi> = Vec::new();
        for repo in state.ci.values() {
            if !(repos.iter()).any(|r| r.host == repo.host && r.slug == repo.slug) {
                repos.push(repo.clone());
            }
        }
        repos
    };
    let before = (each(old).iter())
        .flat_map(|repo| {
            let key = ci::key(&repo.host, &repo.slug);
            (repo.rows.iter()).map(move |row| ((key.clone(), row.subject.clone()), row.state))
        })
        .collect();
    let now = each(new);
    let mut news = ci::ci_news(&before, &now.iter().collect::<Vec<_>>());
    for f in features {
        let (Some(was), Some(is)) = (old.features.get(&f.slug), new.features.get(&f.slug)) else {
            continue;
        };
        for (key, pr) in &is.prs {
            let (Some(Ok(was)), Ok(pr)) = (was.prs.get(key), pr) else {
                continue;
            };
            if was.state != "OPEN" || was.running == 0 || pr.running > 0 {
                continue;
            }
            let Some(link) = f.ship_done(key, ShipStep::OpenPr).and_then(|d| d.url) else {
                continue;
            };
            let on_card = ci::pull_request_of(&link).is_some_and(|(host, slug, n)| {
                (now.iter()).any(|repo| {
                    repo.host.eq_ignore_ascii_case(&host)
                        && repo.slug.eq_ignore_ascii_case(&slug)
                        && (repo.rows.iter()).any(|row| row.subject == ci::Subject::Pr(n))
                })
            });
            if on_card {
                continue;
            }
            let verb = if pr.failed > 0 { "failed" } else { "passed" };
            let mut body = key.clone();
            let failed: Vec<&str> = (pr.failed_checks().iter())
                .map(|c| c.name.as_str())
                .collect();
            if !failed.is_empty() {
                body.push_str(&format!(" \u{b7} {}", failed.join(", ")));
            }
            news.push(ci::CiNews {
                summary: format!("CI {verb}: #{} {}", pr.number, f.title),
                body,
                link,
            });
        }
    }
    news
}

impl super::Daemon {
    /// Client `id` shows `projects` now (`Request::Showing`): each new one's
    /// GitHub state goes to it at once, and a round runs soon for one read
    /// `EVERY` ago or never (`Rounds::due`).
    pub(super) fn showing(&mut self, id: u64, projects: Vec<String>) {
        let Some(s) = self.state.subscribers.iter_mut().find(|s| s.id == id) else {
            return tracing::debug!("flow: connection {id} says what it shows, unsubscribed");
        };
        let projects: BTreeSet<String> = projects.into_iter().collect();
        let new: Vec<String> = projects.difference(&s.shown).cloned().collect();
        s.shown = projects;
        for project in new {
            let Some((version, state)) = self.engine.view.github.get(&project) else {
                continue;
            };
            let reply = || super::Reply::Github {
                project,
                version: *version,
                state: Box::new(state.clone()),
            };
            self.state.tell_those(|s| s.id == id, reply);
        }
    }

    /// Start the GitHub rounds due (`Rounds::due`): of the projects holding
    /// a folder gerdr touched (`state::touched`), those the flow asked for,
    /// the shown ones whose workspaces changed, and the polled ones.
    pub(super) fn github_tick(&mut self) {
        // A test's daemon never asks GitHub.
        if self.of_test() {
            return;
        }
        let now = Instant::now();
        for (dir, pushed) in state::take_touched() {
            for project in self.holding(&dir) {
                self.rounds.ask(&project, pushed, now);
            }
        }
        for project in std::mem::take(&mut self.engine.jobs.github_asked) {
            self.rounds.ask(&project, false, now);
        }
        let shown: BTreeSet<String> = (self.state.subscribers.iter())
            .flat_map(|s| s.shown.iter().cloned())
            .collect();
        for project in &shown {
            if self.rounds.dirs_changed(project, &self.dirs_of(project)) {
                self.rounds.ask(project, false, now);
            }
        }
        let secs = crate::sys::clock::now_secs();
        let view = &self.engine.view;
        let running = |p: &str| running(view, p);
        let paused = |p: &str| {
            (view.github(p)).is_some_and(|s| s.paused_until.is_some_and(|until| until > secs))
        };
        for project in self.rounds.due(now, &shown, running, paused) {
            self.start_round(project);
        }
    }

    /// A GitHub round runs, or a project is polled with no client showing
    /// it: the daemon stays up for its "CI finished" notice.
    pub(super) fn github_busy(&self) -> bool {
        self.rounds
            .busy(Instant::now(), |p| running(&self.engine.view, p))
    }

    /// The projects holding the repository folder `dir` is in: one with a
    /// workspace or a feature's worktree over it, or whose last round read
    /// its repository.
    fn holding(&self, dir: &Path) -> Vec<String> {
        let common = crate::git::runner::common_dir(dir);
        let view = &self.engine.view;
        let over_project = |project: &str| {
            let spaces = view.mirror.workspaces.get(project).into_iter().flatten();
            let repos =
                (view.features.all.get(project).into_iter().flatten()).flat_map(|f| f.repos.iter());
            let dirs = (spaces.map(|s| s.dir.as_path()))
                .chain(repos.flat_map(|r| [r.main.as_path(), r.worktree.as_path()]));
            over(dirs, dir)
        };
        (self.state.held.keys())
            .filter(|p| self.rounds.holds(p, &common) || over_project(p))
            .cloned()
            .collect()
    }

    /// Project `project`'s workspace folders.
    fn dirs_of(&self, project: &str) -> BTreeSet<PathBuf> {
        let spaces = self.engine.view.mirror.workspaces.get(project);
        (spaces.into_iter().flatten())
            .filter(|s| !s.dir.as_os_str().is_empty())
            .map(|s| s.dir.clone())
            .collect()
    }

    /// Read project `project`'s GitHub state off the thread: it comes back
    /// as `Done::Github` (`github_done`).
    fn start_round(&mut self, project: String) {
        let dirs = self.dirs_of(&project);
        self.rounds.started(&project, dirs.clone());
        let secs = crate::sys::clock::now_secs();
        let view = &self.engine.view;
        let ask = Ask {
            dirs: dirs.into_iter().collect(),
            record: self.engine.projects.project(&project).cloned(),
            features: (view.features.all.get(&project).into_iter().flatten())
                .filter(|f| shipped(f, secs))
                .cloned()
                .collect(),
            reviews: view.features.reviews_asked(&project),
            linear: view.linear.clone(),
            pulls: self.rounds.wants_pulls(&project, Instant::now()),
            old: view.github(&project).cloned().unwrap_or_default(),
            project: project.clone(),
        };
        let spawned = (self.engine.feature_sender()).map(|tx| {
            std::thread::Builder::new()
                .name("github round".into())
                .spawn(move || {
                    // The daemon ends only with its loop.
                    let round = read_or_keep(ask, read);
                    let _ = tx.send(crate::features::Done::Github(Box::new(round)));
                })
        });
        if let Some(Err(err)) = &spawned {
            tracing::warn!("flow: reading {project}'s GitHub state: {err}");
        }
        if !matches!(spawned, Some(Ok(_))) {
            self.rounds
                .ended(&project, Instant::now(), false, BTreeSet::new());
        }
    }

    /// Project `round.project`'s round is back: its state is kept, and sent
    /// to every client showing the project if it changed (not only `at`)
    /// or a client asked for it (`Rounds::answers`);
    /// its reviews' pull requests are taken in (`pr_reviews_read`), and the
    /// CI that finished told once.
    pub(super) fn github_done(&mut self, round: Round) {
        self.turn(|d| d.github_round(round));
    }

    /// The rest of `github_done`: it says at the round's project.
    fn github_round(&mut self, round: Round) -> (Option<super::At>, ()) {
        let Round {
            project,
            mut state,
            reviews,
            commons,
            news,
        } = round;
        let held = self.engine.view.github.get_mut(&project);
        let changed = match held {
            Some((_, was)) => {
                let at = std::mem::replace(&mut state.at, was.at);
                let changed = state != *was;
                state.at = at;
                was.at = at;
                changed
            }
            None => true,
        };
        if changed || self.rounds.answers(&project) {
            let version = self.rounds.version(self.state.boot);
            let reply = || super::Reply::Github {
                project: project.clone(),
                version,
                state: Box::new(state.clone()),
            };
            self.state.tell_those(|s| s.shown.contains(&project), reply);
            self.engine
                .view
                .github
                .insert(project.clone(), (version, state));
            self.engine.view.github_to_probes(&project);
        }
        self.rounds
            .ended(&project, Instant::now(), changed, commons);
        self.engine.pr_reviews_read(&project, reviews);
        for news in news {
            self.ci_done(news);
        }
        (Some(super::At::Project(project)), ())
    }

    /// CI that ran finished: every desktop says so in a notification, and
    /// the phones get one push: from one desktop, which holds it while the
    /// user is there (`push_phone`), else from the daemon.
    fn ci_done(&mut self, news: ci::CiNews) {
        let ci::CiNews {
            summary,
            body,
            link,
        } = news;
        let pusher = self.state.any_desktop();
        if pusher.is_none() {
            let note = crate::phone::web_push::Note {
                title: summary.clone(),
                body: body.clone(),
                tag: crate::agents::AgentKey::Ci(link.clone()).to_string(),
                url: link.clone(),
            };
            (self.pusher)
                .get_or_insert_with(crate::phone::web_push::Pusher::start)
                .send(note);
        }
        let desktops: Vec<u64> = (self.state.subscribers.iter())
            .filter(|s| s.kind == super::ClientKind::Desktop)
            .map(|s| s.id)
            .collect();
        for id in desktops {
            let effect = super::engine::Effect::CiDone {
                summary: summary.clone(),
                body: body.clone(),
                link: link.clone(),
                push: Some(id) == pusher,
            };
            self.state.say(id, effect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn shown(projects: &[&str]) -> BTreeSet<String> {
        projects.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn a_round_asked_for_starts_once_the_gather_is_over() {
        let (mut rounds, t) = (Rounds::default(), Instant::now());
        let none = shown(&[]);
        rounds.ask("p", false, t);
        rounds.ask("p", false, t + Duration::from_secs(1));
        assert!(
            rounds
                .due(t + Duration::from_secs(1), &none, |_| false, |_| false)
                .is_empty()
        );
        assert_eq!(rounds.due(t + GATHER, &none, |_| false, |_| false), ["p"]);
        // Asked twice, it ran once.
        rounds.ended("p", t + GATHER, false, BTreeSet::new());
        assert!(
            rounds
                .due(t + GATHER * 2, &none, |_| false, |_| false)
                .is_empty()
        );
    }

    #[test]
    fn one_round_runs_at_a_time_with_one_queued() {
        let (mut rounds, t) = (Rounds::default(), Instant::now());
        let none = shown(&[]);
        rounds.ask("p", false, t);
        assert_eq!(rounds.due(t + GATHER, &none, |_| false, |_| false), ["p"]);
        let later = t + GATHER * 3;
        rounds.ask("p", false, later - GATHER);
        rounds.ask("p", false, later);
        assert!(
            rounds
                .due(later + GATHER, &none, |_| false, |_| false)
                .is_empty()
        );
        let end = later + GATHER * 2;
        rounds.ended("p", end, false, BTreeSet::new());
        assert_eq!(rounds.due(end, &none, |_| false, |_| false), ["p"]);
        rounds.ended("p", end, false, BTreeSet::new());
        assert!(
            rounds
                .due(end + GATHER * 5, &none, |_| false, |_| false)
                .is_empty()
        );
    }

    #[test]
    fn a_push_brings_one_more_round_later() {
        let (mut rounds, t) = (Rounds::default(), Instant::now());
        let none = shown(&[]);
        rounds.ask("p", true, t);
        assert_eq!(rounds.due(t + GATHER, &none, |_| false, |_| false), ["p"]);
        rounds.ended("p", t + GATHER * 2, false, BTreeSet::new());
        assert!(
            rounds
                .due(t + AFTER_PUSH / 2, &none, |_| false, |_| false)
                .is_empty()
        );
        assert_eq!(
            rounds.due(t + AFTER_PUSH, &none, |_| false, |_| false),
            ["p"]
        );
        rounds.ended("p", t + AFTER_PUSH, false, BTreeSet::new());
        let much_later = t + AFTER_PUSH * 5;
        assert!(
            rounds
                .due(much_later, &none, |_| false, |_| false)
                .is_empty()
        );
    }

    #[test]
    fn shown_projects_and_running_ones_are_polled_every_minute() {
        let (mut rounds, t) = (Rounds::default(), Instant::now());
        let p = shown(&["p"]);
        assert_eq!(rounds.due(t, &p, |_| false, |_| false), ["p"]);
        rounds.ended("p", t, false, BTreeSet::new());
        assert!(
            rounds
                .due(t + EVERY / 2, &p, |_| false, |_| false)
                .is_empty()
        );
        assert_eq!(rounds.due(t + EVERY, &p, |_| false, |_| false), ["p"]);
        rounds.ended("p", t + EVERY, true, BTreeSet::new());
        // No client shows it: polled while its CI runs, not once settled.
        let none = shown(&[]);
        let t2 = t + EVERY * 2;
        assert!(rounds.due(t2, &none, |_| false, |_| false).is_empty());
        assert_eq!(rounds.due(t2, &none, |_| true, |_| false), ["p"]);
        rounds.ended("p", t2, false, BTreeSet::new());
        // Nothing changed for long: it drops out.
        let stale = t + EVERY + PENDING_FOR;
        assert!(rounds.due(stale, &none, |_| true, |_| false).is_empty());
        // Paused for the rate limit, a shown one waits.
        assert!(rounds.due(stale, &p, |_| true, |_| true).is_empty());
    }

    #[test]
    fn the_daemon_stays_up_while_unshown_ci_runs() {
        let (mut rounds, t) = (Rounds::default(), Instant::now());
        assert!(!rounds.busy(t, |_| true));
        assert_eq!(rounds.due(t, &shown(&["p"]), |_| false, |_| false), ["p"]);
        assert!(rounds.busy(t, |_| false), "a round runs");
        rounds.ended("p", t, true, BTreeSet::new());
        // No client shows it any more: up while its CI runs, not after.
        assert!(rounds.busy(t + EVERY, |_| true));
        assert!(!rounds.busy(t + EVERY, |_| false));
        assert!(!rounds.busy(t + PENDING_FOR, |_| true));
    }

    #[test]
    fn opened_workspaces_and_repositories_read_are_told() {
        let (mut rounds, t) = (Rounds::default(), Instant::now());
        let dirs: BTreeSet<PathBuf> = [PathBuf::from("/a")].into();
        rounds.ask("p", false, t);
        rounds.due(t + GATHER, &shown(&[]), |_| false, |_| false);
        rounds.started("p", dirs.clone());
        assert!(!rounds.dirs_changed("p", &BTreeSet::new()));
        rounds.ended("p", t + GATHER, false, [PathBuf::from("/a/.git")].into());
        assert!(!rounds.dirs_changed("p", &dirs));
        assert!(rounds.dirs_changed("p", &BTreeSet::new()));
        assert!(rounds.holds("p", Path::new("/a/.git")));
        assert!(!rounds.holds("q", Path::new("/a/.git")));
    }

    #[test]
    fn a_round_started_reads_what_was_asked_before_it() {
        let (mut rounds, t) = (Rounds::default(), Instant::now());
        let p = shown(&["p"]);
        // Asked just before a shown project's first round: that one does.
        rounds.client_asked("p", false, t);
        assert_eq!(rounds.due(t, &p, |_| false, |_| false), ["p"]);
        assert!(rounds.answers("p"));
        rounds.ended("p", t + GATHER / 2, false, BTreeSet::new());
        assert!(rounds.due(t + GATHER, &p, |_| false, |_| false).is_empty());
        // A round not asked by a client sends its state only if changed.
        let later = t + GATHER + EVERY;
        assert_eq!(rounds.due(later, &p, |_| false, |_| false), ["p"]);
        assert!(!rounds.answers("p"));
    }

    #[test]
    fn open_pull_requests_are_read_only_while_asked_for() {
        let (mut rounds, t) = (Rounds::default(), Instant::now());
        assert!(!rounds.wants_pulls("p", t));
        rounds.client_asked("p", false, t);
        assert!(!rounds.wants_pulls("p", t));
        rounds.client_asked("p", true, t);
        assert!(rounds.wants_pulls("p", t + PULLS_FOR / 2));
        assert!(!rounds.wants_pulls("p", t + PULLS_FOR));
        assert!(!rounds.wants_pulls("q", t));
    }

    #[test]
    fn a_round_that_panics_keeps_the_state() {
        let old = GithubState {
            at: 7,
            problems: [("k".into(), "why".into())].into(),
            ..Default::default()
        };
        let ask = Ask {
            project: "p".into(),
            dirs: Vec::new(),
            record: None,
            features: Vec::new(),
            reviews: Vec::new(),
            linear: None,
            pulls: false,
            old: old.clone(),
        };
        let round = read_or_keep(ask, |_| panic!("a read went wrong"));
        assert_eq!(round.project, "p");
        assert_eq!(round.state, old);
        assert!(round.news.is_empty() && round.reviews.is_empty());
    }

    #[test]
    fn a_workspace_with_no_folder_holds_nothing() {
        let dirs = [Path::new(""), Path::new("/a")];
        assert!(over(dirs, Path::new("/a/b")));
        assert!(!over(dirs, Path::new("/c")));
        assert!(!over([Path::new("")], Path::new("/c")));
    }

    #[test]
    fn ci_that_finished_is_news_once() {
        use crate::github::ci::{CiRow, CiState, Group, Subject};
        let repo = |state| RepoCi {
            slug: "o/r".into(),
            host: "github.com".into(),
            rows: vec![CiRow {
                subject: Subject::Branch("main".into()),
                title: None,
                head: None,
                state,
                checks: Vec::new(),
                link: "l".into(),
                group: Group::Branch,
                watched: false,
            }],
            other_prs: 0,
            closed: Vec::new(),
            error: None,
        };
        let of = |state| GithubState {
            // Two roots of one repository: told once.
            ci: [("/a".into(), repo(state)), ("/b".into(), repo(state))].into(),
            ..Default::default()
        };
        let news = news(&of(CiState::Running), &of(CiState::Passed), &[]);
        assert_eq!(news.len(), 1);
        assert_eq!(news[0].summary, "CI passed: main");
        assert!(super::news(&of(CiState::Passed), &of(CiState::Passed), &[]).is_empty());
    }

    #[test]
    fn a_failed_issue_read_keeps_what_was_read() {
        let last = IssuesRead {
            github: vec![("github.com/o/r".into(), Ok(Vec::new()))],
            tickets: vec![("github.com/o/t".into(), Ok(Vec::new()))],
            linear: Some(Ok(Vec::new())),
            ready: Some(Ok(Vec::new())),
            due: None,
        };
        let mut read = IssuesRead {
            github: vec![
                ("github.com/o/r".into(), Err("offline".into())),
                ("github.com/o/new".into(), Err("offline".into())),
            ],
            tickets: vec![("github.com/o/t".into(), Err("offline".into()))],
            linear: Some(Err("offline".into())),
            ready: Some(Err("offline".into())),
            due: None,
        };
        let mut failed = Vec::new();
        keep_issues(&mut read, &last, &mut failed);
        assert_eq!(read.github[0].1, Ok(Vec::new()));
        assert_eq!(read.github[1].1, Err("offline".into()));
        assert_eq!(read.tickets[0].1, Ok(Vec::new()));
        assert_eq!(read.linear, Some(Ok(Vec::new())));
        assert_eq!(read.ready, Some(Ok(Vec::new())));
        // Linear's and the team's aren't GitHub's.
        assert_eq!(failed.len(), 3);
    }
}
