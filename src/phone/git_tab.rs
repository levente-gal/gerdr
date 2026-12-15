//! The git tab: a project's repositories panel (`git::repos`) as a window
//! has it, hosted here for each page showing it (ADR 0027). Its batches,
//! checks and reads are asked of the flow daemon on a link of the page's
//! own (`batches::host`, ADR 0026); its view is drawn as HTML, each click
//! and key on it posted here and handed to the panel as a window hands
//! them. What the panel says apart from itself shows on its top line.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant, SystemTime},
};

use maud::{Markup, html};
use serde_json::Value;
use xkeysym::Keysym;

use super::{Reply, flow_link};
use crate::{
    chrome::{
        ButtonStyle, Check, Density, DetailRow, DetailTab, DiffTone, Hint, REPOS_TREE_SHARE, RepoMark,
        IdentityView, ReposHit, ReposView, Tone, TreeLine, TreeTool,
    },
    git::{
        GitStatus,
        diff::LineKind,
        repos::{
            Outcome, Panel, RepoDir, RepoEvent, RepoItem, RepoJobs, Repos,
            batches::host::{self, Host},
            review,
            steps::{Env, RepoEffect},
        },
        work::Work,
        worktrees::diff::DiffClick,
    },
    keys::ModifiersState,
    ui::{menu::MenuAction, toast::Level},
};

/// How many tree lines and diff rows the tab draws: all of them, short of
/// a repository changed so much the page would choke on it.
// shortcut: a diff past DETAIL_ROWS rows is cut there; a <gerdr-diff> reading
// rows as they scroll in lifts it.
const TREE_ROWS: usize = 1000;
const DETAIL_ROWS: usize = 3000;
/// How many characters a review comment's row holds.
const COMMENT_COLS: usize = 100;
/// How often the repositories' status is read while a page shows the tab.
const STATUS_EVERY: Duration = Duration::from_secs(5);
/// A tab no page has shown for this long is let go.
const GONE_AFTER: Duration = Duration::from_secs(10 * 60);

/// A page's git tab: its panel and what runs for it.
struct Client {
    project: String,
    repos: Repos,
    jobs: RepoJobs,
    /// What the panel said apart from itself, last.
    told: Option<(String, Level)>,
    /// Hands the link's news to the tab's thread.
    news: mpsc::Sender<RepoEvent>,
    /// The folders whose status is read, and what was read.
    dirs: Vec<RepoDir>,
    status: HashMap<PathBuf, GitStatus>,
    /// How many of its page's event streams are open, and when one last was.
    pages: usize,
    seen: Instant,
    /// The commit message as the page last sent it, and how many times the
    /// panel changed it since: the page takes the panel's then.
    sent: String,
    field_gen: u64,
    /// The folder whose repository the panel picks once it lists it.
    want: Option<PathBuf>,
}

static CLIENTS: Mutex<Option<HashMap<String, Client>>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut HashMap<String, Client>) -> T) -> T {
    let mut all = CLIENTS.lock().unwrap_or_else(PoisonError::into_inner);
    f(all.get_or_insert_with(HashMap::new))
}

/// A page's event stream showing the git tab `id`: its reads go on while
/// one is held.
pub(super) struct Showing(String);

impl Drop for Showing {
    fn drop(&mut self) {
        with(|all| {
            if let Some(c) = all.get_mut(&self.0) {
                c.pages = c.pages.saturating_sub(1);
                c.seen = Instant::now();
            }
        });
    }
}

/// Show git tab `id` of project `project`, made the first time, picking
/// the repository at `want` when made.
pub(super) fn show(project: &str, id: &str, want: Option<PathBuf>) -> Showing {
    let made = with(|all| {
        let fresh = all.get(id).is_none_or(|c| c.project != project);
        if fresh {
            let (news, heard) = mpsc::channel();
            let client = Client {
                project: project.to_owned(),
                repos: Repos::default(),
                jobs: RepoJobs::default(),
                told: None,
                news,
                dirs: Vec::new(),
                status: HashMap::new(),
                pages: 0,
                seen: Instant::now(),
                sent: String::new(),
                field_gen: 0,
                want,
            };
            all.insert(id.to_owned(), client);
            let id = id.to_owned();
            std::thread::spawn(move || run(&id, heard));
        }
        let c = all.get_mut(id)?;
        c.pages += 1;
        fresh.then(|| read_status(c))
    });
    if made.is_some() {
        flow_link::CHANGES.bump();
    }
    Showing(id.to_owned())
}

/// Tab `id`'s thread: the flow daemon's news on its link, and its status
/// read every `STATUS_EVERY` while a page shows it; gone once none has for
/// `GONE_AFTER`.
fn run(id: &str, heard: mpsc::Receiver<RepoEvent>) {
    loop {
        let news = match heard.recv_timeout(STATUS_EVERY) {
            Ok(news) => Some(news),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let told = with(|all| {
            let c = all.get_mut(id)?;
            match news {
                Some(news) => {
                    heard_of(c, news);
                    Some(true)
                }
                None if c.pages == 0 && c.seen.elapsed() >= GONE_AFTER => {
                    all.remove(id);
                    None
                }
                None => {
                    if c.pages > 0 {
                        read_status(c);
                    }
                    Some(false)
                }
            }
        });
        match told {
            None => return,
            Some(true) => flow_link::CHANGES.bump(),
            Some(false) => {}
        }
    }
}

/// The panel's side of a host, for one tab.
struct On<'a>(&'a mut Client);

impl Host for On<'_> {
    fn repos(&mut self) -> &mut Repos {
        &mut self.0.repos
    }

    fn jobs(&mut self) -> &mut RepoJobs {
        &mut self.0.jobs
    }

    fn ask_git(&mut self, work: Work) -> bool {
        // A link gone since is made again, once.
        for _ in 0..2 {
            if self.0.jobs.link.is_none() {
                let news = self.0.news.clone();
                let lost = self.0.news.clone();
                let tell: crate::git::work::Tell = Arc::new(move |event| {
                    let _ = news.send(event);
                });
                match crate::flow::client::git_link(tell, move || {
                    let _ = lost.send(RepoEvent::Lost);
                }) {
                    Ok(link) => self.0.jobs.link = Some(link),
                    Err(why) => {
                        tracing::debug!("web git tab: no flow daemon: {why}");
                        self.0.told = Some(("The flow daemon isn't running".into(), Level::Error));
                        return false;
                    }
                }
            }
            let Some(link) = self.0.jobs.link.as_mut() else {
                return false;
            };
            match crate::flow::client::git_ask(link, &work) {
                Ok(()) => return true,
                Err(err) => {
                    tracing::info!("web git tab: the link went: {err}");
                    self.0.jobs.link = None;
                }
            }
        }
        false
    }

    fn tell(&mut self, text: String, level: Level, _action: Option<(String, MenuAction)>) {
        self.0.told = Some((text, level));
    }

    fn reread_git(&mut self) {
        read_status(self.0);
    }

    fn ask_identity(&mut self) {
        crate::git::identity::open(self);
    }

    fn env(&mut self) -> Env {
        env(self.0)
    }

    fn effect(&mut self, effect: RepoEffect) {
        match effect {
            RepoEffect::SaveReview => save_review(self.0),
            RepoEffect::Replay(keys) => {
                for (mods, sym, typed) in keys {
                    let env = env(self.0);
                    let effects = self.0.repos.key(&env, &mods, sym, typed);
                    if let Some(outcome) = host::run_effects(self, effects) {
                        apply(self.0, outcome);
                    }
                }
            }
            // Kept by a window; a press drags nothing here.
            RepoEffect::SaveFolds | RepoEffect::Drags { .. } => {}
            RepoEffect::ReadDiffs(_) | RepoEffect::ReadDetail(_) | RepoEffect::Do(_) => {}
        }
    }
}

fn env(c: &Client) -> Env {
    Env {
        page: (TREE_ROWS, DETAIL_ROWS),
        density: Density::Comfortable,
        tree_share: REPOS_TREE_SHARE,
        cols: COMMENT_COLS,
        sheet_rows: 40,
        now: SystemTime::now(),
        fetching: c.jobs.fetches > 0,
        reads: true,
    }
}

/// Ask for the status of the project's folders, as the flow daemon has
/// its workspaces now.
fn read_status(c: &mut Client) {
    c.dirs = dirs(&c.project);
    let dirs: Vec<PathBuf> = c.dirs.iter().map(|d| d.dir.clone()).collect();
    if !dirs.is_empty() {
        On(c).ask_git(Work::Status { dirs });
    }
}

/// The folders the panel lists of project `id`: each workspace's own, then
/// the worktrees of the features workspaces are on, as a window's
/// (`repo_dirs`).
fn dirs(id: &str) -> Vec<RepoDir> {
    let read = flow_link::with_view(|view| {
        let spaces = view.mirror.workspaces.get(id).cloned().unwrap_or_default();
        let features: Vec<crate::feature::Feature> =
            view.features.all.get(id).into_iter().flatten().cloned().collect();
        (spaces, features)
    });
    let Ok((spaces, features)) = read else {
        return Vec::new();
    };
    let feature_of = |dir: &std::path::Path| features.iter().find(|f| f.dir == dir);
    let mut dirs: Vec<RepoDir> = (spaces.iter().enumerate())
        .filter(|(_, s)| feature_of(&s.dir).is_none())
        .map(|(w, s)| RepoDir {
            dir: s.dir.clone(),
            label: s.label.clone(),
            workspace: w,
            feature_branch: None,
            group: None,
            shipped: false,
        })
        .collect();
    for (w, s) in spaces.iter().enumerate() {
        let Some(feature) = feature_of(&s.dir) else {
            continue;
        };
        for repo in feature.repos.iter().filter(|r| r.touched) {
            dirs.push(RepoDir {
                dir: repo.worktree.clone(),
                label: format!("{} / {}", s.label, repo.name),
                workspace: w,
                feature_branch: repo.branch.clone(),
                group: Some(s.label.clone()),
                shipped: feature.status == crate::feature::Status::Done,
            });
        }
    }
    dirs
}

/// The repositories `dirs` are checkouts of, as `status` read them: one
/// per checkout, named after the first folder in each.
fn items(dirs: &[RepoDir], status: &HashMap<PathBuf, GitStatus>) -> Vec<RepoItem> {
    let mut items: Vec<RepoItem> = Vec::new();
    for d in dirs {
        let Some(status) = status.get(&d.dir) else {
            continue;
        };
        let Some(root) = status.root.clone() else {
            continue;
        };
        if items.iter().any(|i| i.root == root) {
            continue;
        }
        items.push(RepoItem {
            root,
            label: d.label.clone(),
            workspace: d.workspace,
            feature_branch: d.feature_branch.clone(),
            group: d.group.clone(),
            shipped: d.shipped,
            status: status.clone(),
        });
    }
    items
}

/// What the flow daemon said on the tab's link.
fn heard_of(c: &mut Client, news: RepoEvent) {
    match host::event(&mut On(c), news) {
        Some(RepoEvent::Status { asked, git }) => {
            for dir in asked {
                c.status.remove(&dir);
            }
            c.status.extend(git);
            refresh(c);
        }
        Some(RepoEvent::IdentityGuess { serial, guess }) => c.repos.identity_guess(serial, guess),
        Some(RepoEvent::IdentitySaved { serial, result }) => {
            crate::git::identity::saved(&mut On(c), serial, result);
        }
        Some(other) => tracing::debug!("web git tab: not shown here: {other:?}"),
        None => {}
    }
    field_news(c);
}

/// The panel brought in line with the status read, opened the first time.
fn refresh(c: &mut Client) {
    c.repos.items = items(&c.dirs, &c.status);
    let fresh = c.repos.panel.is_none();
    if fresh {
        let mut panel = Panel::new(&c.repos.items);
        match flow_link::review(review::Ask::Project {
            project: c.project.clone(),
        }) {
            Ok(review) => panel.diff.review = review,
            Err(why) => {
                tracing::warn!("web git tab: reading the review: {why}");
                panel.diff.review_unread = true;
            }
        }
        c.repos.panel = Some(panel);
    }
    let env = env(c);
    let effects = c.repos.refresh(&env, None);
    if let Some(outcome) = host::run_effects(&mut On(c), effects) {
        apply(c, outcome);
    }
    if let Some(root) = (c.want.as_ref()).and_then(|dir| c.status.get(dir)).and_then(|s| s.root.clone()) {
        c.want = None;
        apply(c, Outcome::SelectRepo(root));
    }
    if fresh {
        fetch_stale(c);
    }
}

/// Opening the panel fetches the repositories with a remote not fetched in
/// `FETCH_AGE`, as a window's does.
fn fetch_stale(c: &mut Client) {
    let now = SystemTime::now();
    let stale = |status: &GitStatus| {
        status.remote.is_some()
            && (status.fetched)
                .and_then(|t| now.duration_since(t).ok())
                .is_none_or(|age| age > crate::git::repos::batches::FETCH_AGE)
    };
    let roots = crate::git::repos::batches::one_per_repository(
        (c.repos.items.iter())
            .filter(|i| stale(&i.status))
            .map(|i| (i.root.clone(), i.status.common_dir.clone()))
            .collect(),
    );
    if roots.is_empty() || c.jobs.fetches > 0 {
        return;
    }
    if On(c).ask_git(Work::Fetch { roots }) {
        c.jobs.fetches += 1;
    }
}

/// Keep the panel's review comments with the project. What was kept
/// couldn't be read when it opened: read now, what was written since
/// added, else not saved, for saving would lose it.
fn save_review(c: &mut Client) {
    let project = c.project.clone();
    let Some(panel) = c.repos.panel.as_mut() else {
        return;
    };
    let mut review = panel.diff.review.clone();
    if panel.diff.review_unread {
        match flow_link::review(review::Ask::Project {
            project: project.clone(),
        }) {
            Ok(mut kept) => {
                for comment in review.comments {
                    if !kept.comments.contains(&comment) {
                        kept.comments.push(comment);
                    }
                }
                review = kept;
                panel.diff.review = review.clone();
                panel.diff.review_unread = false;
            }
            Err(why) => {
                let text = format!("Couldn't save the review: what was kept couldn't be read: {why}");
                c.told = Some((text, Level::Error));
                return;
            }
        }
    }
    if let Err(why) = flow_link::review(review::Ask::KeepProject { project, review }) {
        tracing::warn!("web git tab: saving the review: {why}");
        c.told = Some((format!("Couldn't save the review: {why}"), Level::Error));
    }
}

/// Do what the panel asked: the batches and checks as every host does, the
/// rest as the web can.
fn apply(c: &mut Client, outcome: Outcome) {
    let Some(outcome) = host::apply(&mut On(c), outcome) else {
        return;
    };
    let refused = |what: &str| format!("{what} is done in a gerdr window");
    let told = match outcome {
        Outcome::Refresh => return read_status(c),
        Outcome::SelectRepo(root) => {
            let env = env(c);
            let effects = c.repos.select_line(&env, &root);
            if let Some(outcome) = host::run_effects(&mut On(c), effects) {
                apply(c, outcome);
            }
            return;
        }
        // The panel closes with its tab; how its files are listed isn't kept.
        Outcome::Close | Outcome::Grouping(_) => return,
        Outcome::Notice(text) => (text.to_owned(), Level::Warning),
        Outcome::Copy { .. } | Outcome::SendReview { .. } => {
            (refused("Copying or sending the review"), Level::Warning)
        }
        Outcome::OpenInZed { .. } => (refused("Opening a file in Zed"), Level::Warning),
        Outcome::RunInTerminal(_) => (refused("Running a command in a terminal"), Level::Warning),
        Outcome::OpenWorkspace(_) | Outcome::OpenCommit { .. } => {
            (refused("Showing that"), Level::Warning)
        }
        Outcome::Cut(_)
        | Outcome::Yank(_)
        | Outcome::Paste(_)
        | Outcome::UndoCut(_)
        | Outcome::RedoCut(_) => (refused("Editing a file from its diff"), Level::Warning),
        // Done by `host::apply`.
        Outcome::Stop
        | Outcome::Batch { .. }
        | Outcome::Confirmed { .. }
        | Outcome::CreateBranch { .. }
        | Outcome::RetryFailed
        | Outcome::SetIdentity => return,
    };
    c.told = Some(told);
}

/// `POST /p/<project>/git`: a click or key on tab `gc`, posted by
/// `git.js` with the commit message as typed. Answered with nothing: the
/// tab's page hears what changed on its event stream.
pub(super) fn act(project: &str, body: &[u8]) -> Reply {
    let ask: Value = serde_json::from_slice(body).unwrap_or_default();
    let id = ask["gc"].as_str().unwrap_or_default();
    let done = with(|all| {
        let c = all.get_mut(id).filter(|c| c.project == project)?;
        c.seen = Instant::now();
        c.told = None;
        take(c, &ask);
        Some(())
    });
    match done {
        Some(()) => {
            flow_link::CHANGES.bump();
            Reply::ok("text/plain; charset=utf-8", "")
        }
        None => Reply::error(404, "No such git tab: reload the page"),
    }
}

/// Hand `ask` to tab `c`'s panel: its commit message, then its click or
/// key.
fn take(c: &mut Client, ask: &Value) {
    if let Some(answer) = ask.get("identity") {
        return identity(c, answer);
    }
    let Some(panel) = c.repos.panel.as_mut() else {
        return;
    };
    if let Some(text) = ask["field"].as_str() {
        if &*panel.field != text {
            panel.field.set(text);
        }
        c.sent = text.to_owned();
    }
    let env = env(c);
    let effects = if let Some(hit) = (ask.get("hit")).and_then(|h| serde_json::from_value::<ReposHit>(h.clone()).ok()) {
        let fits = c.repos.view(&env, "").is_some_and(|view| fits(hit, &view));
        if !fits {
            return;
        }
        let double = ask["double"].as_bool().unwrap_or(false);
        let click = DiffClick {
            double,
            shift: ask["shift"].as_bool().unwrap_or(false),
            ctrl: ask["ctrl"].as_bool().unwrap_or(false),
        };
        c.repos.hit(&env, hit, click, if double { 2 } else { 1 })
    } else if let Some((mods, sym, typed)) = ask["key"].as_str().and_then(|key| key_of(key, ask)) {
        c.repos.key(&env, &mods, sym, typed)
    } else {
        return;
    };
    if let Some(outcome) = host::run_effects(&mut On(c), effects) {
        apply(c, outcome);
    }
    field_news(c);
}

/// The name and email dialog's answer: saved as typed, or closed.
fn identity(c: &mut Client, answer: &Value) {
    let Some(dialog) = c.repos.identity.as_mut() else {
        return;
    };
    let outcome = if answer["save"].as_bool() == Some(true) {
        dialog.name.set(answer["name"].as_str().unwrap_or_default());
        dialog.email.set(answer["email"].as_str().unwrap_or_default());
        dialog.global = answer["global"].as_bool() != Some(false);
        dialog.save()
    } else {
        (!dialog.saving).then_some(crate::git::identity::IdentityOutcome::Cancel)
    };
    if let Some(outcome) = outcome {
        crate::git::identity::apply(&mut On(c), outcome);
    }
}

/// A commit message the panel changed itself (cleared after a commit, a
/// reword filled in) goes to the page: the page then takes it in place of
/// what was typed.
fn field_news(c: &mut Client) {
    let field = (c.repos.panel.as_ref()).map(|p| p.field.to_string()).unwrap_or_default();
    if field != c.sent {
        c.sent = field;
        c.field_gen += 1;
    }
}

/// `hit` is on something `view` shows: an index a page sends is checked
/// before the panel takes it.
fn fits(hit: ReposHit, view: &ReposView) -> bool {
    let tree = view.lines.len();
    let rows = view.detail.rows.len();
    let menu = view.branch.menu.as_ref().map_or(0, |m| m.rows.len());
    match hit {
        ReposHit::Line(i) | ReposHit::Check(i) | ReposHit::Expander(i) | ReposHit::Chip(i) => i < tree,
        ReposHit::Mark(i, _) => i < tree,
        ReposHit::DiffRow(i) | ReposHit::DiffCheck(i) | ReposHit::DiffFold(i) | ReposHit::DiffRestore(i) => {
            i < rows
        }
        ReposHit::BranchRow(i) | ReposHit::BranchDelete(i) => i < menu,
        ReposHit::Mode(i) => view.modes.as_ref().is_some_and(|m| i < m.labels.len()),
        // A window's: what the pointer is over, a drag.
        ReposHit::Splitter | ReposHit::Panel | ReposHit::More => false,
        _ => true,
    }
}

/// The key a page sends (`KeyboardEvent.key`, with its modifiers in
/// `ask`) as a window's: the key itself, and what it types.
fn key_of(key: &str, ask: &Value) -> Option<(ModifiersState, Keysym, Keysym)> {
    let flag = |name: &str| ask[name].as_bool().unwrap_or(false);
    let mods = ModifiersState {
        ctrl: flag("ctrl"),
        alt: flag("alt"),
        shift: flag("shift"),
        logo: false,
    };
    let named = match key {
        "Enter" => Some(Keysym::Return),
        "Escape" => Some(Keysym::Escape),
        "Tab" if mods.shift => Some(Keysym::ISO_Left_Tab),
        "Tab" => Some(Keysym::Tab),
        "Backspace" => Some(Keysym::BackSpace),
        "Delete" => Some(Keysym::Delete),
        "ArrowUp" => Some(Keysym::Up),
        "ArrowDown" => Some(Keysym::Down),
        "ArrowLeft" => Some(Keysym::Left),
        "ArrowRight" => Some(Keysym::Right),
        "PageUp" => Some(Keysym::Page_Up),
        "PageDown" => Some(Keysym::Page_Down),
        "Home" => Some(Keysym::Home),
        "End" => Some(Keysym::End),
        "F1" => Some(Keysym::F1),
        _ => None,
    };
    if let Some(sym) = named {
        return Some((mods, sym, sym));
    }
    let mut chars = key.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    Some((mods, Keysym::from_char(lower), Keysym::from_char(c)))
}

/// The tab's body: its panel as it is now.
pub(super) fn tab(project: &str, title: &str, id: &str) -> Markup {
    let shown = with(|all| {
        let c = all.get(id).filter(|c| c.project == project)?;
        let env = env(c);
        let view = c.repos.view(&env, title);
        let asked = c.repos.identity.as_ref().map(|d| {
            let typed = (d.name.to_string(), d.email.to_string());
            (d.serial, d.view(), typed, d.saving)
        });
        Some((view, c.told.clone(), c.field_gen, asked))
    });
    match shown {
        None => html! { p.quiet { "Opening the repositories…" } },
        Some((None, told, _, _)) => html! {
            @if let Some((text, level)) = told { (told_html(&text, level)) }
            p.quiet { "Reading the repositories…" }
        },
        Some((Some(view), told, field_gen, asked)) => {
            let post = format!("/p/{}/git", super::encode(project));
            html! {
                div.git-host data-gc=(id) data-post=(post) {
                    @if let Some((serial, dialog, typed, saving)) = asked { (identity_html(serial, &dialog, &typed, saving)) }
                    (panel_html(&view, told, field_gen))
                }
            }
        }
    }
}

/// The name and email dialog of opening `serial`, filled with `typed`.
/// Its fields are the browser's once drawn: drawn again only when the
/// server's change (the guess came, a save was refused).
fn identity_html(serial: u64, d: &IdentityView, typed: &(String, String), saving: bool) -> Markup {
    let mut hash = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(typed, &mut hash);
    let fields = format!("git-id-{serial}-{:x}", std::hash::Hasher::finish(&hash));
    html! {
        form #git-identity .git-identity.card aria-label="Name and email for git" {
            h3 { "Name and email for git" }
            p.quiet { (d.body) }
            div #(fields) data-ignore-morph {
                label { "Name" input name="name" autocomplete="name" value=(typed.0) autofocus; }
                label { "Email" input name="email" type="email" autocomplete="email" autocapitalize="off" value=(typed.1); }
                div.scope role="radiogroup" aria-label="Kept for" {
                    label { input type="radio" name="global" value="1" checked[d.global]; "Every repository" }
                    label { input type="radio" name="global" value="0" checked[!d.global]; (d.only) }
                }
            }
            @if let Some(why) = &d.error { p.error role="alert" { (why) } }
            div.buttons {
                button.primary type="submit" disabled[saving] { "Save" }
                button type="button" data-identity="cancel" { "Cancel" }
            }
        }
    }
}

fn told_html(text: &str, level: Level) -> Markup {
    let class = match level {
        Level::Error => "error",
        Level::Warning => "warning",
        Level::Success => "success",
        _ => "info",
    };
    html! { p.told.(class) role="status" { (text) } }
}

/// `hit` as the page posts it.
fn hit(hit: ReposHit) -> String {
    serde_json::to_string(&hit).unwrap_or_default()
}

fn tone(tone: Tone) -> &'static str {
    match tone {
        Tone::Muted => "muted",
        Tone::Normal => "normal",
        Tone::Success => "success",
        Tone::Warning | Tone::Medium => "warning",
        Tone::Error => "error",
    }
}

fn check(check: Check) -> &'static str {
    match check {
        Check::Off => "☐",
        Check::On => "☑",
        Check::Partial => "◩",
    }
}

fn button(h: &Hint) -> Markup {
    let title = match (&h.disabled, h.key.is_empty()) {
        (Some(why), _) => why.clone(),
        (None, false) => format!("{} ({})", h.label, h.key),
        (None, true) => h.label.clone(),
    };
    html! {
        button type="button" .primary[h.style == ButtonStyle::Primary]
            .danger[h.style == ButtonStyle::Destructive]
            disabled[h.disabled.is_some()] title=(title) data-hit=(hit(ReposHit::Button(h.button))) {
            (h.label)
        }
    }
}

fn panel_html(view: &ReposView, told: Option<(String, Level)>, field_gen: u64) -> Markup {
    let menu = view.branch.menu.as_ref();
    html! {
        div #gitp .gitp data-field=(view.field.as_str()) data-gen=(field_gen)
            data-field-focus=(view.field_focused) {
            div.git-head {
                button.branch type="button" disabled[!view.branch.enabled]
                    data-hit=(hit(ReposHit::BranchButton)) title="Switch, create, merge or rebase a branch (Ctrl+S)" {
                    "⎇ " (view.branch.label) @if view.branch.mixed { " …" } " ▾"
                }
                span.summary.(tone(view.summary_tone)) { (view.summary) }
            }
            @if let Some(menu) = menu {
                div.branch-menu {
                    div.query { (menu.placeholder) ": " (menu.query.as_str()) "▏" }
                    @if let Some(create) = &menu.create {
                        button.row.picked[create.picked] type="button" data-hit=(hit(ReposHit::BranchCreate)) {
                            (create.label)
                            @if let Some(problem) = &create.problem { span.error { " · " (problem) } }
                        }
                    }
                    @for (i, row) in menu.rows.iter().enumerate() {
                        @for (_, heading) in menu.headings.iter().filter(|(at, _)| *at == i) {
                            div.heading { (heading) }
                        }
                        div.row.picked[menu.picked == Some(i)] {
                            button type="button" data-hit=(hit(ReposHit::BranchRow(i))) {
                                @if menu.current == Some(i) { "✓ " } (row)
                            }
                            @if menu.deletable.get(i).copied().unwrap_or(false) {
                                button.delete type="button" title="Delete the branch" data-hit=(hit(ReposHit::BranchDelete(i))) { "×" }
                            }
                        }
                    }
                    @if menu.rows.is_empty() { p.quiet { (menu.empty) } }
                }
            }
            @if let Some((text, level)) = told { (told_html(&text, level)) }
            div.git-main {
                section.git-tree aria-label="Repositories" {
                    div.tools {
                        button type="button" title="Unfold every repository and folder (Alt+Right)"
                            data-hit=(hit(ReposHit::Tool(TreeTool::Expand))) { "⊞" }
                        button type="button" title="Fold every repository and folder (Alt+Left)"
                            data-hit=(hit(ReposHit::Tool(TreeTool::Collapse))) { "⊟" }
                        @if view.grouping.is_list() {
                            button type="button" title="List the changed files by folder (Alt+F)"
                                data-hit=(hit(ReposHit::Tool(TreeTool::Folders))) { "Folders" }
                        } @else {
                            button type="button" title="List the changed files flat, by path (Alt+F)"
                                data-hit=(hit(ReposHit::Tool(TreeTool::List))) { "List" }
                        }
                    }
                    @if view.lines.is_empty() { p.quiet { (view.empty) } }
                    @for (i, line) in view.lines.iter().enumerate() {
                        (tree_line(i, line, view.selected == Some(i)))
                    }
                }
                section.git-detail aria-label="Detail" {
                    div.detail-tabs {
                        @for (tab, label) in [(DetailTab::Diff, "Diff"), (DetailTab::Log, "Log"), (DetailTab::Stashes, "Stashes")] {
                            button type="button" .on[view.detail.tab == tab]
                                data-hit=(hit(ReposHit::DetailTab(tab))) { (label) }
                        }
                        span.title { (view.detail.title) }
                        @for h in &view.detail.title_buttons { (button(h)) }
                    }
                    div.rows data-hit=(hit(ReposHit::Detail)) {
                        @for (i, row) in view.detail.rows.iter().enumerate() {
                            (detail_row(i, row, view))
                        }
                    }
                }
            }
            div.git-foot {
                textarea #git-field rows="2" placeholder=(view.placeholder) data-ignore-morph
                    aria-label="Commit message" {}
                @if let Some(error) = &view.error { p.error { (error) } }
                @if let Some(result) = &view.result {
                    div.result.(tone(result.tone)) {
                        span { (result.text) }
                        @for h in &result.buttons { (button(h)) }
                    }
                }
                div.hints { @for h in &view.hints { (button(h)) } }
            }
            @if let Some(sheet) = &view.sheet {
                div.sheet-scrim {
                    div.sheet role="dialog" aria-label=(sheet.title) {
                        h3 { (sheet.title) }
                        @for (name, text, t) in &sheet.lines {
                            p.(tone(*t)) { @if !name.is_empty() { b { (name) } " " } (text) }
                        }
                        div.buttons {
                            @for (k, b) in sheet.buttons.iter().enumerate() {
                                button type="button" .primary[k == sheet.default && !sheet.danger]
                                    .danger[k == sheet.default && sheet.danger]
                                    data-hit=(hit(ReposHit::Button(*b))) { (b.label()) }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn tree_line(i: usize, line: &TreeLine, selected: bool) -> Markup {
    let line_hit = hit(ReposHit::Line(i));
    html! {
        @match line {
            TreeLine::Repo(r) => div.tl.repo.sel[selected].(r.state_class()) style=(indent(r.depth)) data-hit=(line_hit) {
                button.check type="button" data-hit=(hit(ReposHit::Check(i))) aria-label="Check" { (check(r.check)) }
                @if let Some(open) = r.expanded {
                    button.fold type="button" data-hit=(hit(ReposHit::Expander(i))) aria-label="Fold" { @if open { "▾" } @else { "▸" } }
                }
                span.label { (r.label) }
                @if let Some(branch) = &r.branch { span.branch { (branch) } }
                @if r.dirty { span.mark.dirty title="Changes not committed" { "●" } }
                @if r.ahead > 0 {
                    button.mark type="button" title=(RepoMark::Ahead.tip(r)) data-hit=(hit(ReposHit::Mark(i, RepoMark::Ahead))) { "↑" (r.ahead) }
                }
                @if r.behind > 0 {
                    button.mark type="button" title=(RepoMark::Behind.tip(r)) data-hit=(hit(ReposHit::Mark(i, RepoMark::Behind))) { "↓" (r.behind) }
                }
                @if r.stashes > 0 {
                    button.mark type="button" title=(RepoMark::Stashes.tip(r)) data-hit=(hit(ReposHit::Mark(i, RepoMark::Stashes))) { "≡" (r.stashes) }
                }
                @if r.files > 0 { span.counts { span.add { "+" (r.added) } " " span.del { "−" (r.removed) } } }
                @if let Some(chip) = &r.chip {
                    button.chip.(tone(chip.tone)) type="button" title=(chip.tip) data-hit=(hit(ReposHit::Chip(i))) { (chip.text) }
                }
            }
            TreeLine::Dir(d) => div.tl.dir.sel[selected] style=(indent(d.depth)) data-hit=(line_hit) {
                button.check type="button" data-hit=(hit(ReposHit::Check(i))) aria-label="Check" { (check(d.check)) }
                button.fold type="button" data-hit=(hit(ReposHit::Expander(i))) aria-label="Fold" { @if d.open { "▾" } @else { "▸" } }
                span.label { (d.name) "/" }
            }
            TreeLine::File(f) => div.tl.file.sel[selected].conflicted[f.conflicted] style=(indent(f.depth)) data-hit=(line_hit) {
                button.check type="button" data-hit=(hit(ReposHit::Check(i))) aria-label="Check" { (check(f.check)) }
                span.code { (f.code) }
                span.label { (f.path) }
                @if f.edited { span.mark title="Edited from the diff" { "✎" } }
                @if f.comments > 0 { span.mark title="Review comments" { "💬" (f.comments) } }
                span.counts { span.add { "+" (f.added) } " " span.del { "−" (f.removed) } }
            }
            TreeLine::Clean(k) => div.tl.clean.sel[selected] data-hit=(line_hit) {
                span.fold { @if k.open { "▾" } @else { "▸" } }
                span.label {
                    @if k.shipped { "Shipped (" (k.count) ")" } @else { "Nothing to do (" (k.count) ")" }
                }
            }
        }
    }
}

fn indent(depth: usize) -> String {
    format!("padding-left: {}em", 0.3 + depth as f64 * 1.1)
}

fn detail_row(i: usize, row: &DetailRow, view: &ReposView) -> Markup {
    let mark = view.detail.marks.get(i).copied().unwrap_or_default();
    let buttons: Vec<&Hint> = (view.detail.row_buttons.iter())
        .filter(|(at, _)| *at == i)
        .map(|(_, h)| h)
        .collect();
    let row_hit = hit(ReposHit::DiffRow(i));
    html! {
        @match row {
            DetailRow::Text(t) => div.dr.text.cur[mark.selected].(match t.tone { DiffTone::Plain => "plain", DiffTone::Header => "header", DiffTone::Error => "error" })
                data-hit=(row_hit) { (t.text) }
            DetailRow::Repo(r) => div.dr.rrepo data-hit=(row_hit) {
                b { (r.label) }
                @if let Some(branch) = &r.branch { " " span.branch { (branch) } }
                " · " (r.files) " files " span.add { "+" (r.added) } " " span.del { "−" (r.removed) }
            }
            DetailRow::File(f) => div.dr.rfile.cur[mark.selected].sel[f.selected] data-hit=(row_hit) {
                button.fold type="button" data-hit=(hit(ReposHit::DiffFold(i))) { @if f.folded { "▸" } @else { "▾" } }
                @if let Some(c) = f.check {
                    button.check type="button" data-hit=(hit(ReposHit::DiffCheck(i))) { (check(c)) }
                }
                span.code { (f.code) }
                @if let Some(repo) = &f.repo { span.repo { (repo) " / " } }
                b { (f.path) }
                " " span.add { "+" (f.added) } " " span.del { "−" (f.removed) }
                @if let Some(note) = &f.note { " " span.note { (note) } }
                @for h in &buttons { (button(h)) }
            }
            DetailRow::Hunk { context, number } => div.dr.hunk data-hit=(row_hit) { "@@ " (number) " " (context) }
            DetailRow::Line(l) => div.dr.ln.cur[mark.selected].(match l.kind { LineKind::Added => "add", LineKind::Removed => "del", LineKind::Context => "ctx" })
                data-hit=(row_hit) {
                span.n { @if l.kind != LineKind::Added { (l.old) } }
                span.n { @if l.kind != LineKind::Removed { (l.number) } }
                code { (l.text) }
                @for h in &buttons { (button(h)) }
            }
            DetailRow::Note(text) => div.dr.note data-hit=(row_hit) { (text) }
            DetailRow::CommentHead { who, place, .. } => div.dr.chead data-hit=(row_hit) { b { (who) } " · " (place) }
            DetailRow::Comment { text, .. } => div.dr.comment.cur[mark.selected] data-hit=(row_hit) { (text) @for h in &buttons { (button(h)) } }
            DetailRow::Editor { text, .. } => div.dr.editor data-hit=(row_hit) { (text) "▏" }
        }
    }
}

trait StateClass {
    fn state_class(&self) -> &'static str;
}

impl StateClass for crate::chrome::RepoLine {
    fn state_class(&self) -> &'static str {
        use crate::chrome::LineState as S;
        match self.state {
            S::Settled => "settled",
            S::Attention => "attention",
            S::Armed(_) => "armed",
            S::Busy(_) => "busy",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::ReposButton;

    #[test]
    fn a_page_key_is_a_windows_key() {
        let ask = serde_json::json!({"shift": true});
        let (mods, sym, typed) = key_of("C", &ask).unwrap();
        assert!(mods.shift && !mods.ctrl);
        assert_eq!((sym, typed), (Keysym::c, Keysym::C));
        let (_, sym, _) = key_of("Tab", &ask).unwrap();
        assert_eq!(sym, Keysym::ISO_Left_Tab);
        let (mods, sym, _) = key_of("Enter", &serde_json::json!({"ctrl": true})).unwrap();
        assert!(mods.ctrl);
        assert_eq!(sym, Keysym::Return);
        assert!(key_of("Shift", &ask).is_none());
    }

    #[test]
    fn a_hit_past_what_is_shown_is_dropped() {
        let mut view = ReposView::diff_only(
            String::new(),
            String::new(),
            None,
            Vec::new(),
            Default::default(),
            None,
            Density::Comfortable,
        );
        view.detail.rows = vec![DetailRow::Note("n".into())];
        assert!(fits(ReposHit::DiffRow(0), &view));
        assert!(!fits(ReposHit::DiffRow(1), &view));
        assert!(!fits(ReposHit::Line(0), &view));
        assert!(!fits(ReposHit::BranchRow(0), &view));
        assert!(fits(ReposHit::Button(ReposButton::Commit), &view));
        assert!(!fits(ReposHit::Splitter, &view));
        // As a page posts it, and back.
        let posted = hit(ReposHit::Mark(3, RepoMark::Ahead));
        let back: ReposHit = serde_json::from_str(&posted).unwrap();
        assert_eq!(back, ReposHit::Mark(3, RepoMark::Ahead));
    }

    #[test]
    fn the_panel_shows_its_lines_escaped_with_their_hits() {
        let mut view = ReposView::diff_only(
            "proj".into(),
            "main · 1 dirty".into(),
            None,
            vec![Hint {
                button: ReposButton::Commit,
                label: "Commit".into(),
                key: "Ctrl+Enter".into(),
                disabled: Some("Check files <first>".into()),
                style: ButtonStyle::Primary,
            }],
            Default::default(),
            None,
            Density::Comfortable,
        );
        view.detail.rows = vec![DetailRow::Line(crate::git::diff::Line {
            kind: LineKind::Added,
            text: "<b>x</b>".into(),
            raw: None,
            number: 7,
            old: 0,
            words: Default::default(),
            syntax: Default::default(),
        })];
        let html = panel_html(&view, Some(("Done <ok>".into(), Level::Success)), 2).into_string();
        assert!(html.contains("&lt;b&gt;x&lt;/b&gt;"));
        assert!(html.contains("Done &lt;ok&gt;"));
        assert!(html.contains("title=\"Check files &lt;first&gt;\" data-hit=\"{&quot;Button&quot;:&quot;Commit&quot;}\""));
        assert!(html.contains("disabled"));
        assert!(html.contains(r#"data-hit="{&quot;DiffRow&quot;:0}""#));
        assert!(html.contains(r#"data-gen="2""#));
        assert!(!html.contains("<b>x"));
    }
}
