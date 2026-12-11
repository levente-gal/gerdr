//! The Set up home repository form's model: what the user is typing, and
//! what a key does. Its pages are the folder and repositories, the review,
//! and how the setup goes; Add repository has the first and the last. What
//! it asks for comes back as an `Outcome`; what the flow daemon says of the
//! setup comes in with `Form::came`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::geometry::{Logical, Size};
use crate::keys::ModifiersState;
use xkeysym::Keysym;

use super::add::ignore_line;
use super::{
    Ask, Author, CopyFile, Entry, Github, Plan, RepoFrom, RepoPlan, Review, Standing, Step, Work,
};
use crate::{
    chrome::{
        ButtonStyle, HomeSetupHit, HomeSetupView, SetupMark, SetupRow, SetupTone, home_setup_lines,
    },
    git::runner::Identity,
    projects::menu::{expand, repo_url},
    sys::paths::tilde,
    ui::key_table::{self, Binding, alias},
    ui::text_field::{Edit, TextField},
};

/// The form's place in the UI model.
#[derive(Debug, Default)]
pub(crate) struct HomeSetup {
    /// The form, while it is open.
    pub form: Option<Form>,
    /// Those closed half filled, for their next opening.
    pub parked: Vec<Form>,
    /// The projects whose setup was seen at work: how it ends is told.
    pub working: BTreeSet<String>,
}

impl HomeSetup {
    /// Open the form for `kind` on `project` named `name`: as it was left.
    pub fn open(&mut self, kind: Kind, project: &str, name: &str) -> &mut Form {
        self.park();
        let left = (self.parked.iter())
            .position(|f| f.kind.same(&kind) && (kind == Kind::New || f.project == project));
        let form = match left {
            Some(i) => {
                let mut form = self.parked.remove(i);
                form.waits = Waits::Opened;
                form.error = None;
                // Found again as it opens.
                form.page = Page::Folder;
                (form.spot, form.first) = (None, 0);
                form
            }
            None => Form::new(kind, project, name),
        };
        self.form.insert(form)
    }

    /// Close the form, what was typed in it kept.
    pub fn park(&mut self) {
        if let Some(form) = self.form.take()
            && form.typed
        {
            self.parked.push(form);
        }
    }

    /// Project `old` has the id `new` now.
    pub fn renamed(&mut self, old: &str, new: &str) {
        let forms = self.form.iter_mut().chain(&mut self.parked);
        for form in forms.filter(|f| f.project == old) {
            form.project = new.to_owned();
        }
    }
}

/// What the form is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A project not in the list yet.
    New,
    /// A project there already.
    Setup,
    /// One more repository in the home in `home`.
    Add { home: PathBuf },
}

impl Kind {
    fn same(&self, other: &Kind) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Folder,
    Review,
    Progress,
}

/// What of the daemon's the form waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waits {
    Nothing,
    /// Where the setup stands, as it opens.
    Opened,
    /// The project's folder and repositories, to fill the first page.
    Fill,
    /// What going on asked for.
    Next,
}

/// Something on the form the keyboard can be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Name,
    Folder,
    /// A repository of the list.
    Repo(usize),
    /// The field adding one.
    Source,
    /// Add repository's: a private GitHub repository for a new one, and
    /// its owner.
    SourceGithub,
    SourceOwner,
    Toml,
    Agents,
    Entry(usize),
    AuthorName,
    AuthorEmail,
    Github,
    GithubOwner,
    GithubName,
    /// Where to push, when gerdr couldn't make the repository.
    Url,
    /// A file to copy.
    File(usize),
}

/// What the form asks gerdr to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Close it; `done`: the user is done with the setup too, whose
    /// standing can go.
    Close {
        done: bool,
    },
    Ask(Ask),
    /// Open the project's workspaces from the home in this folder.
    Open(PathBuf),
    /// Pick an agent to draft the files of the home in this folder.
    Draft(PathBuf),
}

/// What a key does, as the form's table says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Step { back: bool },
    Page(isize),
    Side { on: bool },
    Tick,
    Remove,
    Line,
    Skip,
    Draft,
    Go,
    Esc,
}

/// What the keys read of the form now.
struct KeyCtx {
    /// There is something to go between.
    spots: bool,
    /// The keyboard is on a file's text.
    file: bool,
    tick: bool,
    choice: bool,
    remove: bool,
    /// The page has files to copy on offer, or a setup that failed: what
    /// can be let go.
    offer: bool,
    /// A home just set up, an agent can draft in.
    draft: bool,
    /// Its primary button can be pressed.
    go: bool,
}

/// The form's keys: the handler and the hints read them. Enter on a file's
/// text goes on to the next row (`Form::go`): the setup starts from there
/// with Ctrl+Enter only, as a line break meant isn't a start.
const KEYS: &[Binding<KeyCtx, Key>] = &[
    Binding {
        chord: "Enter",
        does: |c| (c.go && !c.file).then_some(Key::Go),
        footer: true,
        f1: "Go on",
    },
    alias("Enter", |c: &KeyCtx| c.file.then_some(Key::Go)),
    Binding {
        chord: "Ctrl+Enter",
        does: |c| (c.go && c.file).then_some(Key::Go),
        footer: true,
        f1: "Go on, from anywhere",
    },
    alias("Ctrl+Enter", |c: &KeyCtx| c.go.then_some(Key::Go)),
    Binding {
        chord: "Shift+Enter",
        does: |c| c.file.then_some(Key::Line),
        footer: true,
        f1: "Break the line",
    },
    Binding {
        chord: "Space",
        does: |c| c.tick.then_some(Key::Tick),
        footer: true,
        f1: "Tick the row or untick it",
    },
    Binding {
        chord: "Left",
        does: |c| c.choice.then_some(Key::Side { on: false }),
        footer: true,
        f1: "Choose another",
    },
    Binding {
        chord: "Right",
        does: |c| c.choice.then_some(Key::Side { on: true }),
        footer: true,
        f1: "Choose another",
    },
    Binding {
        chord: "Del",
        does: |c| c.remove.then_some(Key::Remove),
        footer: true,
        f1: "Take the repository out",
    },
    Binding {
        chord: "Ctrl+Shift+Del",
        does: |c| c.offer.then_some(Key::Skip),
        footer: true,
        f1: "Copy none of the files, or leave a failed setup where it is",
    },
    Binding {
        chord: "Ctrl+Alt+D",
        does: |c| c.draft.then_some(Key::Draft),
        footer: true,
        f1: "Have an agent draft the home's files",
    },
    Binding {
        chord: "Tab",
        does: |c| c.spots.then_some(Key::Step { back: false }),
        footer: true,
        f1: "Go to the next or previous row",
    },
    Binding {
        chord: "Shift+Tab",
        does: |c| c.spots.then_some(Key::Step { back: true }),
        footer: false,
        f1: "Go to the next or previous row",
    },
    alias("Down", |_| Some(Key::Step { back: false })),
    alias("Up", |_| Some(Key::Step { back: true })),
    // In a file Ctrl+K deletes to the end of the line.
    alias("Ctrl+J", |c: &KeyCtx| {
        (!c.file).then_some(Key::Step { back: false })
    }),
    alias("Ctrl+K", |c: &KeyCtx| {
        (!c.file).then_some(Key::Step { back: true })
    }),
    alias("PgDn", |_| Some(Key::Page(1))),
    alias("PgUp", |_| Some(Key::Page(-1))),
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Esc),
        footer: true,
        f1: "Go back, or close",
    },
];

/// The review page: what was found, as the user changes it.
#[derive(Clone, Debug)]
struct Reviewed {
    /// As the daemon proposed it.
    review: Review,
    toml: TextField,
    agents: TextField,
    entries: Vec<Entry>,
    name: TextField,
    email: TextField,
    github: bool,
    /// The GitHub owner, of `Review::owners`.
    owner: usize,
    github_name: TextField,
    /// Files edited before that the daemon now proposes otherwise.
    replaced: Vec<&'static str>,
}

impl Reviewed {
    /// `review`, with what the user changed in `old`, seen before it.
    fn new(review: Review, old: Option<Reviewed>) -> Self {
        let plan = &review.plan;
        let name = format!("{}-ai-setup", crate::projects::slugify(&plan.name, &[]));
        let github = plan.github.clone();
        let mut new = Self {
            toml: TextField::multiline(&plan.project_toml),
            agents: TextField::multiline(&plan.agents_md),
            entries: plan.entries.clone(),
            name: plan.author.name.as_str().into(),
            email: plan.author.email.as_str().into(),
            github: github.is_some(),
            owner: (github.as_ref())
                .and_then(|g| review.owners.iter().position(|o| *o == g.owner))
                .unwrap_or(0),
            github_name: github.map_or(name, |g| g.name).into(),
            replaced: Vec::new(),
            review,
        };
        // Its start in view, not its end.
        new.toml.click(0, false, 1);
        new.agents.click(0, false, 1);
        let Some(old) = old else {
            return new;
        };
        let was = &old.review.plan;
        let now = &new.review.plan;
        let mut replaced = Vec::new();
        for (field, mut left, proposed, before, file) in [
            (
                &mut new.toml,
                old.toml,
                &now.project_toml,
                &was.project_toml,
                ".gerdr/project.toml",
            ),
            (
                &mut new.agents,
                old.agents,
                &now.agents_md,
                &was.agents_md,
                "AGENTS.md",
            ),
        ] {
            if *left == **before {
                continue;
            }
            // Proposed otherwise now: undo brings the user's text back.
            if proposed != before {
                left.set(proposed);
                replaced.push(file);
            }
            *field = left;
        }
        new.replaced = replaced;
        for entry in &mut new.entries {
            if let Some(left) = old.entries.iter().find(|e| e.name == entry.name) {
                entry.commit = left.commit && !entry.repo;
            }
        }
        if *old.name != *was.author.name || *old.email != *was.author.email {
            (new.name, new.email) = (old.name, old.email);
        }
        new.github = old.github;
        let owner = old.review.owners.get(old.owner);
        new.owner = (owner.and_then(|o| new.review.owners.iter().position(|n| n == o)))
            .unwrap_or(new.owner);
        if *old.github_name != *"" {
            new.github_name = old.github_name;
        }
        new
    }

    fn author(&self) -> Identity {
        Identity {
            name: self.name.trim().to_owned(),
            email: self.email.trim().to_owned(),
        }
    }

    /// Whether a new repository of the plan is to have one on GitHub.
    fn repo_on_github(&self) -> bool {
        (self.review.plan.repos.iter()).any(|r| matches!(r.from, RepoFrom::New { github: Some(_) }))
    }

    /// The plan to do, or what is wrong, and where.
    fn plan(&self) -> Result<Plan, (Spot, String)> {
        let who = self.author();
        if let Some(problem) = who.problem() {
            let spot = match who.name.is_empty() || problem.contains("name") {
                true => Spot::AuthorName,
                false => Spot::AuthorEmail,
            };
            return Err((spot, problem.into()));
        }
        let owner = self.review.owners.get(self.owner);
        let on_github = |name: &str| match owner {
            Some(owner) => Ok(Github {
                owner: owner.clone(),
                name: name.to_owned(),
            }),
            None => Err((Spot::Github, NO_OWNERS.to_owned())),
        };
        let mut plan = self.review.plan.clone();
        for repo in &mut plan.repos {
            if let RepoFrom::New {
                github: Some(github),
            } = &mut repo.from
            {
                *github = on_github(&github.name)?;
            }
        }
        plan.github = match self.github {
            true if !is_name(self.github_name.trim()) => {
                let why = "A GitHub repository's name has letters, digits, -, _ and . only.";
                return Err((Spot::GithubName, why.into()));
            }
            true => Some(on_github(self.github_name.trim())?),
            false => None,
        };
        plan.entries = self.entries.clone();
        plan.project_toml = self.toml.to_string();
        plan.agents_md = self.agents.to_string();
        plan.author = Author {
            name: who.name,
            email: who.email,
        };
        Ok(plan)
    }

    /// The `.gitignore`'s lines, the entries ticked left out of it.
    fn gitignore(&self) -> Vec<String> {
        let names =
            |line: &str, entry: &Entry| line.trim_end_matches('/') == ignore_line(&entry.name);
        let mut lines: Vec<String> = (self.review.gitignore.lines())
            .filter(|line| !self.entries.iter().any(|e| e.commit && names(line, e)))
            .map(str::to_owned)
            .collect();
        for entry in self.entries.iter().filter(|e| !e.commit) {
            if !lines.iter().any(|line| names(line, entry)) {
                let end = if entry.dir { "/" } else { "" };
                lines.push(format!("{}{end}", ignore_line(&entry.name)));
            }
        }
        lines
    }
}

const NO_OWNERS: &str = "gerdr couldn't reach GitHub: run gh auth login, then go back and look \
                         again, or untick the GitHub repositories.";

/// Whether `name` can be a repository's and its folder's.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '-'])
        && (name.chars()).all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// What is typed to add a repository: cloned from a url or GitHub's
/// `owner/repo`, else a new one of that name.
fn repo_typed(typed: &str) -> Result<RepoPlan, String> {
    let typed = typed.trim();
    if let Some((url, folder)) = repo_url(typed, None) {
        return Ok(RepoPlan {
            folder,
            from: RepoFrom::Clone { url },
        });
    }
    if !is_name(typed) {
        return Err(
            "Type a url or GitHub's owner/repo to clone, or a name for a new repository.".into(),
        );
    }
    Ok(RepoPlan {
        folder: typed.to_owned(),
        from: RepoFrom::New { github: None },
    })
}

/// The form, while it is open or parked.
#[derive(Debug)]
pub(crate) struct Form {
    /// The project's id; a new one's, the one it is to have.
    pub project: String,
    pub kind: Kind,
    pub page: Page,
    waits: Waits,
    pub name: TextField,
    folder: TextField,
    repos: Vec<RepoPlan>,
    /// The project's own repositories were found and are in `repos`.
    found: bool,
    source: TextField,
    source_github: bool,
    source_owner: TextField,
    /// Why a new folder is proposed, on the first page.
    notes: Vec<String>,
    review: Option<Reviewed>,
    /// How the setup goes, on the progress page.
    standing: Option<Standing>,
    /// The files on offer, as ticked here.
    files: Vec<CopyFile>,
    url: TextField,
    spot: Option<Spot>,
    /// The first row shown, and whether the one with the keyboard is
    /// brought into view.
    pub first: usize,
    pub follow: bool,
    error: Option<String>,
    pub hover: Option<HomeSetupHit>,
    /// Something was typed: closed, it waits for the next opening.
    typed: bool,
}

impl Form {
    fn new(kind: Kind, project: &str, name: &str) -> Self {
        Self {
            project: project.to_owned(),
            waits: match kind {
                Kind::New => Waits::Nothing,
                _ => Waits::Opened,
            },
            kind,
            page: Page::Folder,
            name: name.into(),
            folder: TextField::default(),
            repos: Vec::new(),
            found: false,
            source: TextField::default(),
            source_github: false,
            source_owner: TextField::default(),
            notes: Vec::new(),
            review: None,
            standing: None,
            files: Vec::new(),
            url: TextField::default(),
            spot: None,
            first: 0,
            follow: true,
            error: None,
            hover: None,
            typed: false,
        }
    }

    /// Start the form on `typed`, the folder of a new project or a
    /// repository of it, unless it was typed in already.
    pub fn starts_on(&mut self, typed: &str) {
        let field = match repo_url(typed, crate::home_dir().as_deref()) {
            Some(_) => &mut self.source,
            None => &mut self.folder,
        };
        if field.trim().is_empty() {
            field.set(typed);
        }
    }

    fn turn(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            (self.spot, self.first, self.follow) = (None, 0, true);
        }
    }

    /// The daemon says the project's setup stands so now: what the form
    /// asks or does then.
    pub fn came(&mut self, standing: Standing) -> Option<Outcome> {
        match standing {
            // Someone else was done with it.
            Standing::Idle if self.page == Page::Progress => {
                return Some(Outcome::Close { done: false });
            }
            // What an earlier look came to, or none did: looked at now.
            Standing::Idle | Standing::LookFailed { .. } if self.waits == Waits::Opened => {
                self.waits = Waits::Nothing;
                if self.kind == Kind::Setup && !self.found {
                    self.waits = Waits::Fill;
                    return Some(Outcome::Ask(Ask::Look {
                        name: self.name.trim().to_owned(),
                        folder: None,
                        repos: None,
                    }));
                }
            }
            // The look of an earlier opening: it fills the page too.
            Standing::Looking
                if self.waits == Waits::Opened && self.kind == Kind::Setup && !self.found =>
            {
                self.waits = Waits::Fill;
            }
            Standing::Idle | Standing::Looking => {}
            Standing::Review(_) if matches!(self.kind, Kind::Add { .. }) => {}
            Standing::Review(review) => match self.waits {
                Waits::Opened | Waits::Fill => {
                    self.waits = Waits::Nothing;
                    self.fill(*review);
                }
                Waits::Next => {
                    self.waits = Waits::Nothing;
                    self.review = Some(Reviewed::new(*review, self.review.take()));
                    self.typed = true;
                    self.turn(Page::Review);
                }
                // Another gerdr's.
                Waits::Nothing => {}
            },
            Standing::LookFailed { why } => {
                if std::mem::replace(&mut self.waits, Waits::Nothing) != Waits::Nothing {
                    self.error = Some(why);
                }
            }
            Standing::Working(_) | Standing::Failed { .. } | Standing::Done { .. } => {
                self.waits = Waits::Nothing;
                // What was typed is what is being done.
                self.typed = false;
                self.turn(Page::Progress);
                let files = match &standing {
                    Standing::Done { offer, .. } => offer.clone(),
                    _ => Vec::new(),
                };
                if files.is_empty() || self.files.is_empty() {
                    self.files = files;
                }
                self.error = None;
                self.standing = Some(standing);
            }
        }
        None
    }

    /// The daemon didn't take what was asked: it can be asked again.
    pub fn refused(&mut self) {
        self.waits = Waits::Nothing;
    }

    /// The project was added to the list: it isn't again.
    pub fn added(&mut self, project: String) {
        self.project = project;
        self.kind = Kind::Setup;
    }

    /// Fill the first page with what was found, leaving what was typed.
    fn fill(&mut self, review: Review) {
        if self.folder.trim().is_empty() {
            let home = crate::home_dir();
            self.folder
                .set(&tilde(&review.plan.folder, home.as_deref()));
        }
        let mut repos = review.plan.repos;
        let typed = std::mem::take(&mut self.repos);
        let more = |r: &RepoPlan| !repos.iter().any(|f| f.folder == r.folder);
        let typed: Vec<RepoPlan> = typed.into_iter().filter(more).collect();
        repos.extend(typed);
        self.repos = repos;
        self.notes = review.notes;
        self.found = true;
    }

    fn work(&self) -> Option<&Work> {
        match self.standing.as_ref()? {
            Standing::Working(work)
            | Standing::Failed { work, .. }
            | Standing::Done { work, .. } => Some(work),
            _ => None,
        }
    }

    fn failed(&self) -> bool {
        matches!(self.standing, Some(Standing::Failed { .. }))
    }

    fn done(&self) -> bool {
        matches!(self.standing, Some(Standing::Done { .. }))
    }

    /// Whether the failed step is one a pasted url goes on from.
    fn wants_url(&self) -> bool {
        let Some(Standing::Failed { work, .. }) = &self.standing else {
            return false;
        };
        match work.steps.iter().find(|(_, done)| !done) {
            Some((Step::Github | Step::Push, _)) => true,
            Some((Step::Repo(folder), _)) => (work.plan.repos.iter()).any(|r| {
                r.folder == *folder && matches!(r.from, RepoFrom::New { github: Some(_) })
            }),
            _ => false,
        }
    }

    /// What the form shows on an output of `size`, each row with the spot
    /// the keyboard can be on there.
    fn rows(&self, size: Size<i32, Logical>) -> Vec<(Option<Spot>, SetupRow)> {
        let mut rows = Rows {
            size,
            rows: Vec::new(),
        };
        match (self.page, &self.kind) {
            (Page::Progress, _) => self.progress_rows(&mut rows),
            (Page::Folder, Kind::Add { .. }) => self.add_rows(&mut rows),
            (Page::Folder, _) => self.folder_rows(&mut rows),
            (Page::Review, _) => {
                if let Some(review) = &self.review {
                    review.rows(&mut rows);
                }
            }
        }
        match self.waits {
            Waits::Next if self.page == Page::Folder && !matches!(self.kind, Kind::Add { .. }) => {
                rows.say("Looking at the folder\u{2026}")
            }
            Waits::Next => rows.say("Asking the flow\u{2026}"),
            Waits::Fill => rows.say("Looking for the project's repositories\u{2026}"),
            Waits::Opened | Waits::Nothing => {}
        }
        rows.rows
    }

    fn folder_rows(&self, rows: &mut Rows) {
        if self.kind == Kind::New {
            rows.field(Spot::Name, "Project", &self.name, "Its name");
        }
        let hint = "Left empty, gerdr proposes one";
        rows.field(Spot::Folder, "Home folder", &self.folder, hint);
        for note in &self.notes {
            rows.say(note);
        }
        rows.head("Repositories");
        for (i, repo) in self.repos.iter().enumerate() {
            let (tick, detail) = match &repo.from {
                RepoFrom::Here { .. } => (None, "already there".to_owned()),
                RepoFrom::Clone { url } => (None, format!("cloned from {url}")),
                RepoFrom::New { github: None } => (
                    Some(false),
                    "new and empty, tick for a private GitHub repository".into(),
                ),
                RepoFrom::New { github: Some(_) } => {
                    (Some(true), "new, with a private GitHub repository".into())
                }
            };
            let row = SetupRow::Item {
                tick,
                label: repo.folder.clone(),
                detail,
                off: false,
                remove: true,
            };
            rows.spot(Spot::Repo(i), row);
        }
        rows.field(Spot::Source, "Add", &self.source, SOURCE_HINT);
        if self.repos.is_empty() {
            rows.say("With none, the project starts as a home alone. You can add one later.");
        }
    }

    fn add_rows(&self, rows: &mut Rows) {
        rows.field(Spot::Source, "Repository", &self.source, SOURCE_HINT);
        let new = matches!(
            repo_typed(&self.source),
            Ok(RepoPlan {
                from: RepoFrom::New { .. },
                ..
            })
        );
        if new {
            let label = "Private GitHub repository";
            rows.tick(Spot::SourceGithub, label, "", self.source_github);
            if self.source_github {
                let hint = "You, or an organization";
                rows.field(Spot::SourceOwner, "GitHub owner", &self.source_owner, hint);
            }
        }
        rows.say(ADD_LEAVES);
    }

    fn progress_rows(&self, rows: &mut Rows) {
        let Some(work) = self.work() else {
            return;
        };
        let now = work.steps.iter().position(|(_, done)| !done);
        for (i, (step, done)) in work.steps.iter().enumerate() {
            let mark = match (done, Some(i) == now) {
                (true, _) => SetupMark::Done,
                (false, true) if self.failed() => SetupMark::Failed,
                (false, true) => SetupMark::Now,
                (false, false) => SetupMark::Waiting,
            };
            let label = step_words(step, work);
            rows.rows.push((None, SetupRow::Step { label, mark }));
        }
        match &self.standing {
            Some(Standing::Failed { why, .. }) => {
                rows.text(why, SetupTone::Error);
                if self.wants_url() {
                    rows.say(
                        "Or make an empty private repository yourself and paste its url, to push there.",
                    );
                    let hint = "git@github.com:owner/repo.git";
                    rows.field(Spot::Url, "Push to", &self.url, hint);
                }
                rows.say(
                    "What is done stays, also if you stop here. Continue goes on from that step.",
                );
            }
            Some(Standing::Done { .. }) => {
                rows.say(match work.add {
                    true if work.steps.is_empty() && self.files.is_empty() => {
                        "There is nothing to copy."
                    }
                    true if work.steps.is_empty() => "Your other checkouts have files git ignores.",
                    true => {
                        "The repository is there. gerdr edited the home's files for it: \
                             commit them when you are ready."
                    }
                    false => "The home repository is set up.",
                });
                if !self.files.is_empty() {
                    rows.head("Copy ignored files from your other checkouts?");
                }
                let home = crate::home_dir();
                for (i, file) in self.files.iter().enumerate() {
                    let to = (file.to.strip_prefix(&work.plan.folder)).unwrap_or(&file.to);
                    let from = format!("from {}", tilde(&file.from, home.as_deref()));
                    let to = to.display().to_string();
                    rows.tick(Spot::File(i), &to, &from, file.ticked);
                }
            }
            _ => rows.say("You can close this: the setup goes on."),
        }
    }

    /// The spots of the page, in order.
    fn spots(&self) -> Vec<Spot> {
        // How wide its text wraps doesn't change them.
        (self.rows((1000, 1000).into()).into_iter())
            .filter_map(|(spot, _)| spot)
            .collect()
    }

    /// Where the keyboard is.
    fn at(&self) -> Option<Spot> {
        let spots = self.spots();
        (self.spot.filter(|s| spots.contains(s))).or_else(|| spots.first().copied())
    }

    fn step(&mut self, back: bool) {
        let spots = self.spots();
        if spots.is_empty() {
            // Nothing to stand on: the rows move.
            self.follow = false;
            self.scroll(if back { -1 } else { 1 });
            return;
        }
        let at = self.at();
        let i = spots.iter().position(|s| Some(*s) == at).unwrap_or(0);
        let by = if back { spots.len() - 1 } else { 1 };
        self.spot = Some(spots[(i + by) % spots.len()]);
    }

    /// Move the rows shown by `by`.
    pub fn scroll(&mut self, by: isize) {
        self.follow = false;
        self.first = self.first.saturating_add_signed(by);
    }

    /// The field with the keyboard.
    pub fn field_mut(&mut self) -> Option<&mut TextField> {
        let at = self.at()?;
        let review = self.review.as_mut();
        Some(match at {
            Spot::Name => &mut self.name,
            Spot::Folder => &mut self.folder,
            Spot::Source => &mut self.source,
            Spot::SourceOwner => &mut self.source_owner,
            Spot::Url => &mut self.url,
            Spot::Toml => &mut review?.toml,
            Spot::Agents => &mut review?.agents,
            Spot::AuthorName => &mut review?.name,
            Spot::AuthorEmail => &mut review?.email,
            Spot::GithubName => &mut review?.github_name,
            Spot::Repo(_)
            | Spot::SourceGithub
            | Spot::Entry(_)
            | Spot::Github
            | Spot::GithubOwner
            | Spot::File(_) => return None,
        })
    }

    /// Whether the keyboard is on a file's text.
    pub fn on_file(&self) -> bool {
        matches!(self.at(), Some(Spot::Toml | Spot::Agents))
    }

    fn key_ctx(&self) -> KeyCtx {
        let at = self.at();
        KeyCtx {
            spots: at.is_some(),
            file: self.on_file(),
            tick: match at {
                Some(Spot::Repo(i)) => {
                    (self.repos.get(i)).is_some_and(|r| matches!(r.from, RepoFrom::New { .. }))
                }
                Some(Spot::Entry(_) | Spot::Github | Spot::SourceGithub | Spot::File(_)) => true,
                _ => false,
            },
            choice: at == Some(Spot::GithubOwner),
            remove: matches!(at, Some(Spot::Repo(_))),
            offer: self.offers() || self.page == Page::Progress && self.failed(),
            draft: self.drafts(),
            go: self.go_word().is_some(),
        }
    }

    /// Whether files to copy are on offer.
    fn offers(&self) -> bool {
        self.page == Page::Progress && self.done() && !self.files.is_empty()
    }

    /// Whether an agent can draft the files of the home set up.
    fn drafts(&self) -> bool {
        self.page == Page::Progress
            && self.done()
            && !self.offers()
            && self.waits != Waits::Next
            && self.work().is_some_and(|w| !w.add)
    }

    /// The primary button's label, when there is one.
    fn go_word(&self) -> Option<&'static str> {
        match self.page {
            Page::Folder if matches!(self.kind, Kind::Add { .. }) => Some("Add repository"),
            Page::Folder => Some("Next"),
            Page::Review => Some("Start"),
            Page::Progress if self.failed() => Some("Continue"),
            Page::Progress if self.offers() => Some("Copy"),
            Page::Progress if self.done() => Some("Open project"),
            Page::Progress => None,
        }
    }

    /// The page's buttons, each with the key it is, the primary last.
    fn buttons(&self) -> Vec<(&'static str, Key)> {
        let mut buttons = match self.page {
            Page::Review => vec![("Back", Key::Esc)],
            Page::Progress if self.offers() => vec![("Skip", Key::Skip)],
            Page::Progress if self.failed() => vec![("Close", Key::Esc), ("Stop here", Key::Skip)],
            Page::Progress if self.drafts() => {
                vec![
                    ("Close", Key::Esc),
                    ("Draft with agent\u{2026}", Key::Draft),
                ]
            }
            _ => vec![("Close", Key::Esc)],
        };
        buttons.extend(self.go_word().map(|word| (word, Key::Go)));
        buttons
    }

    /// What `key` is hinted with.
    fn word(&self, key: &Key) -> String {
        match key {
            Key::Go if self.page == Page::Folder && self.adds() => "add".into(),
            Key::Go => self.go_word().unwrap_or_default().to_lowercase(),
            Key::Line => "new line".into(),
            Key::Step { .. } => "next row".into(),
            Key::Tick => "tick".into(),
            Key::Side { .. } => "choose".into(),
            Key::Remove => "remove".into(),
            Key::Skip if self.offers() => "skip".into(),
            Key::Skip => "stop here".into(),
            Key::Draft => "draft".into(),
            Key::Esc if self.page == Page::Review => "back".into(),
            Key::Esc if self.typed => "keep draft".into(),
            Key::Esc => "close".into(),
            Key::Page(_) => String::new(),
        }
    }

    /// Whether Enter adds what is typed to the list.
    fn adds(&self) -> bool {
        self.at() == Some(Spot::Source)
            && !matches!(self.kind, Kind::Add { .. })
            && !self.source.trim().is_empty()
    }

    pub fn view(&self, size: Size<i32, Logical>) -> HomeSetupView {
        let at = self.at();
        let rows = self.rows(size);
        let focus = (at.is_some())
            .then(|| rows.iter().position(|(spot, _)| *spot == at))
            .flatten();
        let buttons = (self.buttons().into_iter())
            .map(|(word, key)| {
                let style = match key {
                    Key::Go if self.waits == Waits::Next => ButtonStyle::Off,
                    Key::Go => ButtonStyle::Primary,
                    _ => ButtonStyle::Plain,
                };
                (word, style)
            })
            .collect();
        let title = match (self.work(), &self.kind) {
            (Some(work), _) if work.add && work.steps.is_empty() => "Copy ignored files",
            (Some(work), _) if work.add => "Add repository",
            (None, Kind::Add { .. }) => "Add repository",
            _ => "Set up home repository",
        };
        let name = self.name.trim();
        HomeSetupView {
            title: match self.kind == Kind::New || name.is_empty() {
                true => title.into(),
                false => format!("{title} \u{b7} {name}"),
            },
            focus,
            rows: rows.into_iter().map(|(_, row)| row).collect(),
            first: self.first,
            follow: self.follow,
            error: (self.error.as_deref())
                .map(|why| home_setup_lines(why, size))
                .unwrap_or_default(),
            keys: key_table::joined(key_table::hints(KEYS, &self.key_ctx(), |key| {
                self.word(key)
            })),
            buttons,
            hover: self.hover,
        }
    }

    /// Handle a key: `sym` is the key's own symbol, `typed` what it types.
    /// `first` and `shown`: the first row drawn and how many were; `seen`:
    /// whether the one with the keyboard was.
    pub fn key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
        (first, shown, seen): (usize, usize, bool),
    ) -> Option<Outcome> {
        if sym.is_modifier_key() {
            return None;
        }
        self.first = first;
        self.follow = true;
        let Some(key) = key_table::press(KEYS, &self.key_ctx(), mods, sym) else {
            if let Some(field) = self.field_mut()
                && field.key(mods, sym, typed) == Edit::Changed
            {
                self.error = None;
                self.typed = true;
            }
            return None;
        };
        match key {
            // Nothing happens to a row out of sight: it comes into view.
            Key::Tick | Key::Side { .. } | Key::Remove if !seen => {}
            Key::Step { back } => self.step(back),
            Key::Page(by) => self.scroll(by * shown.saturating_sub(1).max(1) as isize),
            Key::Side { on } => self.choose(on),
            Key::Tick => self.tick(),
            Key::Remove => self.remove(),
            Key::Line => {
                if let Some(field) = self.field_mut() {
                    field.newline();
                    self.typed = true;
                }
            }
            Key::Skip => return Some(self.skip()),
            Key::Draft => return self.draft(),
            // Not from a file's text: a line break was meant, maybe.
            Key::Go if self.on_file() && !mods.ctrl => self.step(false),
            Key::Go => return self.go(),
            Key::Esc => return self.back(),
        }
        None
    }

    /// The left button, or Esc.
    fn back(&mut self) -> Option<Outcome> {
        self.error = None;
        if self.page == Page::Review {
            self.waits = Waits::Nothing;
            self.turn(Page::Folder);
            return None;
        }
        Some(Outcome::Close {
            done: self.done() && !self.offers(),
        })
    }

    /// Copy none of the files on offer, or leave the setup as it failed.
    fn skip(&mut self) -> Outcome {
        match self.failed() {
            true => Outcome::Close { done: true },
            false => self.copy(Vec::new()),
        }
    }

    fn draft(&self) -> Option<Outcome> {
        Some(Outcome::Draft(self.work()?.plan.folder.clone()))
    }

    fn copy(&mut self, files: Vec<CopyFile>) -> Outcome {
        self.waits = Waits::Next;
        self.files.clear();
        Outcome::Ask(Ask::Copy { files })
    }

    /// Wrong at `spot`, for this reason.
    fn wrong(&mut self, spot: Spot, why: impl Into<String>) -> Option<Outcome> {
        self.spot = Some(spot);
        self.follow = true;
        self.error = Some(why.into());
        None
    }

    /// The primary button, or Enter.
    fn go(&mut self) -> Option<Outcome> {
        if self.waits == Waits::Next {
            return None;
        }
        self.error = None;
        let ask = match self.page {
            Page::Folder => match self.kind.clone() {
                Kind::Add { home } => self.add(home)?,
                _ => self.look()?,
            },
            Page::Review => match self.review.as_ref()?.plan() {
                Ok(plan) => Ask::Start {
                    plan: Box::new(plan),
                },
                Err((spot, why)) => return self.wrong(spot, why),
            },
            Page::Progress if self.failed() => {
                let url = self.url.trim();
                Ask::Continue {
                    url: (self.wants_url() && !url.is_empty()).then(|| url.to_owned()),
                }
            }
            Page::Progress if self.offers() => {
                let ticked = self.files.iter().filter(|f| f.ticked).cloned().collect();
                return Some(self.copy(ticked));
            }
            Page::Progress if self.done() => {
                return Some(Outcome::Open(self.work()?.plan.folder.clone()));
            }
            Page::Progress => return None,
        };
        self.waits = Waits::Next;
        Some(Outcome::Ask(ask))
    }

    /// What Add repository asks, the page filled.
    fn add(&mut self, home: PathBuf) -> Option<Ask> {
        let mut repo = match repo_typed(&self.source) {
            Ok(repo) => repo,
            Err(why) => {
                self.wrong(Spot::Source, why);
                return None;
            }
        };
        if let RepoFrom::New { github } = &mut repo.from
            && self.source_github
        {
            let owner = self.source_owner.trim();
            if !is_name(owner) {
                self.wrong(Spot::SourceOwner, "Type the GitHub owner it goes under.");
                return None;
            }
            *github = Some(Github {
                owner: owner.to_owned(),
                name: repo.folder.clone(),
            });
        }
        Some(Ask::Add { home, repo })
    }

    /// What Next asks, the page filled; what is typed to add a repository
    /// is added first, and all Enter does in its field.
    fn look(&mut self) -> Option<Ask> {
        if self.waits == Waits::Fill {
            self.error = Some("The project's repositories are still looked for.".into());
            return None;
        }
        let only = self.adds();
        if !self.source.trim().is_empty() {
            match repo_typed(&self.source) {
                Ok(repo) if self.repos.iter().any(|r| r.folder == repo.folder) => {
                    let why = format!("There is a repository called {} already.", repo.folder);
                    self.wrong(Spot::Source, why);
                    return None;
                }
                Ok(repo) => self.repos.push(repo),
                Err(why) => {
                    self.wrong(Spot::Source, why);
                    return None;
                }
            }
            self.source.clear();
        }
        if only {
            return None;
        }
        let name = self.name.trim().to_owned();
        if name.is_empty() {
            self.wrong(Spot::Name, "Type the project's name.");
            return None;
        }
        let typed = self.folder.trim();
        if !(typed.is_empty() || typed.starts_with('/') || typed.starts_with('~')) {
            let why = "Type the folder from the top: /\u{2026} or ~/\u{2026}.";
            self.wrong(Spot::Folder, why);
            return None;
        }
        Some(Ask::Look {
            name,
            folder: expand(typed, crate::home_dir().as_deref()),
            // Not found: the project's own, as the daemon finds them.
            repos: (self.kind == Kind::New || self.found || !self.repos.is_empty())
                .then(|| self.repos.clone()),
        })
    }

    /// The name is another project's.
    pub fn name_taken(&mut self) {
        self.waits = Waits::Nothing;
        self.wrong(Spot::Name, "There is a project of that name already.");
    }

    fn choose(&mut self, on: bool) {
        if let Some(review) = &mut self.review {
            let n = review.review.owners.len().max(1);
            review.owner = (review.owner + if on { 1 } else { n - 1 }) % n;
        }
    }

    fn tick(&mut self) {
        self.typed |= self.page != Page::Progress;
        match self.at() {
            Some(Spot::Repo(i)) => {
                if let Some(RepoPlan {
                    folder,
                    from: RepoFrom::New { github },
                }) = self.repos.get_mut(i)
                {
                    *github = match github {
                        Some(_) => None,
                        // Its owner is the home's, picked on the review.
                        None => Some(Github {
                            owner: String::new(),
                            name: folder.clone(),
                        }),
                    };
                }
            }
            Some(Spot::SourceGithub) => self.source_github = !self.source_github,
            Some(Spot::File(i)) => {
                if let Some(file) = self.files.get_mut(i) {
                    file.ticked = !file.ticked;
                }
            }
            Some(Spot::Entry(i)) => {
                if let Some(review) = &mut self.review
                    && let Some(entry) = review.entries.get_mut(i)
                {
                    entry.commit = !entry.commit && !entry.repo;
                }
            }
            Some(Spot::Github) => match &mut self.review {
                Some(review) if !review.github && review.review.owners.is_empty() => {
                    self.error = Some(NO_OWNERS.into());
                }
                Some(review) => review.github = !review.github,
                None => {}
            },
            _ => {}
        }
    }

    fn remove(&mut self) {
        if let Some(Spot::Repo(i)) = self.at()
            && i < self.repos.len()
        {
            self.repos.remove(i);
            self.typed = true;
            // The next one, the one before the last, or the field.
            self.spot = match self.repos.len() {
                0 => Some(Spot::Source),
                n => Some(Spot::Repo(i.min(n - 1))),
            };
        }
    }

    /// A press on `hit` of the form as drawn on an output of `size`.
    pub fn click(&mut self, hit: HomeSetupHit, size: Size<i32, Logical>) -> Option<Outcome> {
        let row = match hit {
            HomeSetupHit::Button(i) => {
                return match self.buttons().get(i)?.1 {
                    Key::Skip => Some(self.skip()),
                    Key::Draft => self.draft(),
                    Key::Go => {
                        // What is being added goes along.
                        if self.adds() {
                            self.spot = None;
                        }
                        self.go()
                    }
                    _ => self.back(),
                };
            }
            HomeSetupHit::Field(i) | HomeSetupHit::Item(i) | HomeSetupHit::Remove(i) => i,
            HomeSetupHit::Choice(i, _) => i,
        };
        if let Some((Some(spot), _)) = self.rows(size).get(row) {
            self.spot = Some(*spot);
        }
        match hit {
            HomeSetupHit::Item(_) if self.key_ctx().tick => self.tick(),
            HomeSetupHit::Remove(_) => self.remove(),
            HomeSetupHit::Choice(_, on) => self.choose(on),
            _ => {}
        }
        None
    }
}

const SOURCE_HINT: &str = "A url or owner/repo to clone, or a new name";
const ADD_LEAVES: &str = "gerdr puts it in the home's folder and edits the home's files for it. \
                          The edits are left for you to commit.";

/// What `step` of `work` is called.
fn step_words(step: &Step, work: &Work) -> String {
    match step {
        Step::Init => "Make the folder a git repository".into(),
        Step::Repo(folder) => {
            let from = work.plan.repos.iter().find(|r| r.folder == *folder);
            match from.map(|r| &r.from) {
                Some(RepoFrom::New { github: None }) => format!("Make {folder}"),
                Some(RepoFrom::New { github: Some(_) }) => {
                    format!("Make {folder} and its GitHub repository")
                }
                Some(RepoFrom::Here { .. }) => format!("Use {folder}, already there"),
                _ => format!("Clone {folder}"),
            }
        }
        Step::Files if work.add => "Edit the home's files".into(),
        Step::Files => "Write the home's files".into(),
        Step::Commit => "Commit them".into(),
        Step::Github => "Make the private GitHub repository".into(),
        Step::Push => "Push to it".into(),
        Step::Settings => "Take its settings into the project".into(),
    }
}

/// What a toast says of the setup of project `name` that just ended.
pub(crate) fn ended(standing: &Standing, name: &str) -> Option<(String, bool)> {
    match standing {
        // All but the copy after it is done.
        Standing::Failed { work, .. } if work.steps.iter().all(|(_, done)| *done) => {
            Some((format!("Copying files into {name} failed"), false))
        }
        Standing::Done { work, .. } if work.add && work.steps.is_empty() => Some((
            format!("{name}'s clones lack files your other checkouts have"),
            true,
        )),
        Standing::Done { work, .. } if work.add => {
            Some((format!("Repository added to {name}"), true))
        }
        Standing::Done { .. } => Some((format!("{name}'s home repository is set up"), true)),
        Standing::Failed { work, .. } => {
            let step = (work.steps.iter().find(|(_, done)| !done))
                .map(|(step, _)| format!(" at \u{201c}{}\u{201d}", step_words(step, work)))
                .unwrap_or_default();
            let what = match work.add {
                true => format!("Adding a repository to {name}"),
                false => format!("Setting up {name}'s home repository"),
            };
            Some((format!("{what} failed{step}"), false))
        }
        _ => None,
    }
}

/// The rows of a page, as they are put together.
struct Rows {
    size: Size<i32, Logical>,
    rows: Vec<(Option<Spot>, SetupRow)>,
}

impl Rows {
    fn spot(&mut self, spot: Spot, row: SetupRow) {
        self.rows.push((Some(spot), row));
    }

    fn text(&mut self, text: &str, tone: SetupTone) {
        for line in home_setup_lines(text, self.size) {
            self.rows.push((None, SetupRow::Text(line, tone)));
        }
    }

    fn head(&mut self, text: &str) {
        self.text(text, SetupTone::Heading);
    }

    fn say(&mut self, text: &str) {
        self.text(text, SetupTone::Muted);
    }

    fn field(&mut self, spot: Spot, label: &'static str, field: &TextField, hint: &str) {
        let row = SetupRow::Field {
            label,
            line: field.line(),
            placeholder: hint.to_owned(),
        };
        self.spot(spot, row);
    }

    fn file(&mut self, spot: Spot, name: &str, field: &TextField) {
        self.head(name);
        self.spot(spot, SetupRow::File { line: field.line() });
    }

    fn tick(&mut self, spot: Spot, label: &str, detail: &str, on: bool) {
        let row = SetupRow::Item {
            tick: Some(on),
            label: label.to_owned(),
            detail: detail.to_owned(),
            off: false,
            remove: false,
        };
        self.spot(spot, row);
    }
}

impl Reviewed {
    fn rows(&self, rows: &mut Rows) {
        let plan = &self.review.plan;
        let home = crate::home_dir();
        rows.say(&format!(
            "The home goes in {}. Nothing is written until you start.",
            tilde(&plan.folder, home.as_deref())
        ));
        for note in &self.review.notes {
            rows.say(note);
        }
        for file in &self.replaced {
            rows.say(&format!(
                "{file} is proposed anew, as the home changed: Ctrl+Z in it brings your text back."
            ));
        }
        rows.head("Repositories");
        for repo in &plan.repos {
            rows.say(&match &repo.from {
                RepoFrom::Here { .. } => format!("{}: already there", repo.folder),
                RepoFrom::Clone { url } => format!("{}: cloned from {url}", repo.folder),
                RepoFrom::New { github: None } => format!("{}: new and empty", repo.folder),
                RepoFrom::New { github: Some(_) } => {
                    format!("{}: new, with a private GitHub repository", repo.folder)
                }
            });
        }
        if plan.repos.is_empty() {
            rows.say("None yet");
        }
        rows.file(Spot::Toml, ".gerdr/project.toml", &self.toml);
        rows.file(Spot::Agents, "AGENTS.md", &self.agents);
        rows.head(".gitignore");
        for line in self.gitignore() {
            rows.say(&line);
        }
        if !self.entries.is_empty() {
            rows.head("Also in the folder");
            rows.say("Ticked ones are committed. Git ignores the others.");
        }
        for (i, entry) in self.entries.iter().enumerate() {
            let end = if entry.dir { "/" } else { "" };
            let label = format!("{}{end}", entry.name);
            if entry.repo {
                let row = SetupRow::Item {
                    tick: None,
                    label,
                    detail: "holds a repository, never committed".into(),
                    off: true,
                    remove: false,
                };
                rows.rows.push((None, row));
            } else {
                let detail = if entry.commit { "" } else { "ignored" };
                rows.tick(Spot::Entry(i), &label, detail, entry.commit);
            }
        }
        if !self.review.left_out.is_empty() {
            rows.head("Left out, not committed");
            for line in &self.review.left_out {
                rows.say(line);
            }
        }
        rows.head("Commit");
        rows.field(Spot::AuthorName, "Author", &self.name, "Your name");
        rows.field(Spot::AuthorEmail, "Email", &self.email, "you@example.com");
        let label = "Private GitHub repository";
        rows.tick(Spot::Github, label, "for the home", self.github);
        if self.github || self.repo_on_github() {
            let owner = self.review.owners.get(self.owner);
            let row = SetupRow::Choice {
                label: "GitHub owner",
                value: owner.cloned().unwrap_or_default(),
            };
            rows.spot(Spot::GithubOwner, row);
        }
        if self.github {
            let hint = "project-ai-setup";
            rows.field(Spot::GithubName, "GitHub name", &self.github_name, hint);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SIZE: (i32, i32) = (870, 720);

    fn press(form: &mut Form, chord: &str) -> Option<Outcome> {
        let (mods, sym) = crate::keys::hint_key(chord).unwrap();
        form.key(&mods, sym, sym, (0, 9, true))
    }

    fn type_in(form: &mut Form, text: &str) {
        for c in text.chars() {
            let sym = Keysym::from_char(c);
            assert_eq!(
                form.key(&ModifiersState::default(), sym, sym, (0, 9, true)),
                None
            );
        }
    }

    fn go_to(form: &mut Form, spot: Spot) {
        for _ in 0..form.spots().len() {
            if form.at() == Some(spot) {
                return;
            }
            press(form, "Tab");
        }
        panic!("{spot:?} isn't on the page");
    }

    fn repo(folder: &str, from: RepoFrom) -> RepoPlan {
        RepoPlan {
            folder: folder.into(),
            from,
        }
    }

    fn entry(name: &str, dir: bool, commit: bool, repo: bool) -> Entry {
        Entry {
            name: name.into(),
            dir,
            commit,
            repo,
        }
    }

    fn review() -> Review {
        let github = Some(Github {
            owner: String::new(),
            name: "tools".into(),
        });
        Review {
            plan: Plan {
                name: "Acme".into(),
                folder: "/srv/acme".into(),
                repos: vec![
                    repo(
                        "api",
                        RepoFrom::Here {
                            url: "git@github.com:acme/api.git".into(),
                        },
                    ),
                    repo(
                        "web",
                        RepoFrom::Clone {
                            url: "git@github.com:acme/web.git".into(),
                        },
                    ),
                    repo("tools", RepoFrom::New { github }),
                ],
                entries: vec![
                    entry("docs", true, true, false),
                    entry("Timesheets", true, false, false),
                    entry("old-app", true, false, true),
                ],
                project_toml: "name = \"Acme\"\n\n[[workspace]]\nlabel = \"api\"\ndir = \"api\"\n\
                               \n[[repo]]\ndir = \"api\"\nurl = \"git@github.com:acme/api.git\"\n\
                               \n[workflow.verify]\napi = \"python manage.py test -v3\"\n"
                    .into(),
                agents_md: "# Acme\n\nThe home of Acme's repositories.\n".into(),
                author: Author {
                    name: "Octo Cat".into(),
                    email: "octo@acme.dev".into(),
                },
                github: Some(Github {
                    owner: "acme".into(),
                    name: "acme-ai-setup".into(),
                }),
            },
            gitignore: "/api/\n/web/\n/tools/\n/Timesheets/\n".into(),
            left_out: vec!["The workspace ~/notes: it is outside the home".into()],
            owners: vec!["octocat".into(), "acme".into()],
            notes: vec![
                "/srv holds other projects' repositories too, so a new folder is proposed.".into(),
            ],
        }
    }

    fn reviewing(review: Review) -> Form {
        let mut form = Form::new(Kind::Setup, "acme", "Acme");
        form.came(Standing::Review(Box::new(review.clone())));
        assert!(matches!(
            press(&mut form, "Enter"),
            Some(Outcome::Ask(Ask::Look { .. }))
        ));
        form.came(Standing::Review(Box::new(review)));
        assert_eq!(form.page, Page::Review);
        form
    }

    fn work(add: bool, done: usize) -> Work {
        let steps = [
            Step::Init,
            Step::Repo("web".into()),
            Step::Repo("tools".into()),
            Step::Files,
            Step::Commit,
            Step::Settings,
            Step::Github,
            Step::Push,
        ];
        Work {
            plan: review().plan,
            add,
            steps: (steps.into_iter().enumerate())
                .map(|(i, step)| (step, i < done))
                .collect(),
        }
    }

    fn failed(done: usize) -> Standing {
        Standing::Failed {
            work: work(false, done),
            why: "GraphQL: octocat does not have the correct permissions to execute \
                  `CreateRepository` (createRepository)"
                .into(),
        }
    }

    fn offer() -> Vec<CopyFile> {
        let file = |name: &str, ticked| CopyFile {
            from: format!("/srv/old/web/{name}").into(),
            to: format!("/srv/acme/web/{name}").into(),
            ticked,
        };
        vec![file(".env", true), file("db.sqlite3", false)]
    }

    /// The pages, for the golden images.
    pub(crate) fn pages() -> Vec<(&'static str, HomeSetupView)> {
        let size = SIZE.into();
        let mut first = Form::new(Kind::Setup, "acme", "Acme");
        first.came(Standing::Review(Box::new(review())));
        go_to(&mut first, Spot::Repo(2));
        let top = reviewing(review());
        let mut end = reviewing(review());
        go_to(&mut end, Spot::GithubOwner);
        let mut stopped = Form::new(Kind::Setup, "acme", "Acme");
        stopped.came(failed(6));
        let mut working = Form::new(Kind::Setup, "acme", "Acme");
        working.came(Standing::Working(work(false, 2)));
        let mut done = Form::new(Kind::Setup, "acme", "Acme");
        done.came(Standing::Done {
            work: work(false, 8),
            offer: offer(),
        });
        let mut draft = Form::new(Kind::Setup, "acme", "Acme");
        draft.came(Standing::Done {
            work: work(false, 8),
            offer: Vec::new(),
        });
        let home = PathBuf::from("/srv/acme");
        let mut add = Form::new(Kind::Add { home }, "acme", "Acme");
        add.came(Standing::Idle);
        type_in(&mut add, "tools");
        go_to(&mut add, Spot::SourceGithub);
        press(&mut add, "Space");
        press(&mut add, "Enter");
        [
            ("home_setup_folder", first),
            ("home_setup_review", top),
            ("home_setup_review_end", end),
            ("home_setup_working", working),
            ("home_setup_failed", stopped),
            ("home_setup_done", done),
            ("home_setup_draft", draft),
            ("home_setup_add", add),
        ]
        .map(|(name, form)| (name, form.view(size)))
        .into()
    }

    #[test]
    fn its_keys_table_holds_together() {
        let mut ctxs = Vec::new();
        for bits in 0..256u32 {
            let bit = |n: u32| bits & (1 << n) != 0;
            ctxs.push(KeyCtx {
                spots: bit(0),
                file: bit(1),
                tick: bit(2),
                choice: bit(3),
                remove: bit(4),
                offer: bit(5),
                go: bit(6),
                draft: bit(7),
            });
        }
        key_table::check(KEYS, &ctxs);
    }

    #[test]
    fn opened_it_asks_where_the_setup_stands_then_fills_the_first_page() {
        let mut form = Form::new(Kind::Setup, "acme", "Acme");
        let look = form.came(Standing::Idle);
        assert_eq!(
            look,
            Some(Outcome::Ask(Ask::Look {
                name: "Acme".into(),
                folder: None,
                repos: None,
            }))
        );
        // Closed and opened meanwhile, it fills as well.
        let mut again = Form::new(Kind::Setup, "acme", "Acme");
        again.came(Standing::Looking);
        again.came(Standing::Review(Box::new(review())));
        assert_eq!(again.repos.len(), 3);
        // Not asked twice, and Next waits for it.
        assert_eq!(form.came(Standing::Idle), None);
        assert_eq!(press(&mut form, "Enter"), None);
        assert!(form.error.is_some());
        form.came(Standing::Looking);
        form.came(Standing::Review(Box::new(review())));
        assert_eq!(form.page, Page::Folder);
        assert_eq!(&*form.folder, "/srv/acme");
        assert_eq!(form.repos.len(), 3);
        // One that failed or is at work shows at once.
        for standing in [failed(6), Standing::Working(work(false, 2))] {
            let mut form = Form::new(Kind::Setup, "acme", "Acme");
            assert_eq!(form.came(standing), None);
            assert_eq!(form.page, Page::Progress);
        }
    }

    #[test]
    fn a_new_project_is_named_and_its_repositories_listed() {
        let mut form = Form::new(Kind::New, "", "");
        assert_eq!(press(&mut form, "Enter"), None);
        assert!(form.error.is_some(), "it has no name");
        type_in(&mut form, "Acme");
        go_to(&mut form, Spot::Source);
        for repo in ["acme/web", "tools", "~/x/y", "web"] {
            form.source.set(repo);
            assert_eq!(press(&mut form, "Enter"), None, "Enter only adds");
        }
        // Neither a path nor a name twice is taken.
        assert!(form.error.is_some());
        form.source.clear();
        go_to(&mut form, Spot::Repo(1));
        press(&mut form, "Space");
        let wanted = vec![
            repo(
                "web",
                RepoFrom::Clone {
                    url: "git@github.com:acme/web.git".into(),
                },
            ),
            repo(
                "tools",
                RepoFrom::New {
                    github: Some(Github {
                        owner: String::new(),
                        name: "tools".into(),
                    }),
                },
            ),
        ];
        assert_eq!(form.repos, wanted);
        go_to(&mut form, Spot::Repo(0));
        press(&mut form, "Del");
        assert_eq!(form.repos, wanted[1..]);
        go_to(&mut form, Spot::Folder);
        type_in(&mut form, "code");
        assert_eq!(press(&mut form, "Enter"), None, "no full path");
        form.folder.set("/srv/acme");
        assert_eq!(
            press(&mut form, "Enter"),
            Some(Outcome::Ask(Ask::Look {
                name: "Acme".into(),
                folder: Some("/srv/acme".into()),
                repos: Some(wanted[1..].to_vec()),
            }))
        );
        assert_eq!(press(&mut form, "Enter"), None, "asked once");
        // Why it couldn't look shows, and it can be asked again.
        form.came(Standing::LookFailed {
            why: "no such folder".into(),
        });
        assert_eq!(form.error.as_deref(), Some("no such folder"));
        assert!(press(&mut form, "Enter").is_some());
    }

    #[test]
    fn it_starts_on_what_the_new_project_form_has() {
        let mut form = Form::new(Kind::New, "", "Acme");
        form.starts_on("acme-org/no-such-folder-repo");
        form.starts_on("/srv/acme");
        assert_eq!(&*form.source, "acme-org/no-such-folder-repo");
        assert_eq!(&*form.folder, "/srv/acme");
        form.starts_on("/srv/other");
        assert_eq!(&*form.folder, "/srv/acme");
    }

    #[test]
    fn no_repositories_at_all_is_sent_as_none_listed() {
        let mut form = Form::new(Kind::New, "", "Acme");
        assert!(matches!(
            press(&mut form, "Enter"),
            Some(Outcome::Ask(Ask::Look { folder: None, repos: Some(r), .. })) if r.is_empty()
        ));
    }

    #[test]
    fn start_sends_the_plan_as_reviewed() {
        let mut form = reviewing(review());
        assert_eq!(form.at(), Some(Spot::Toml));
        // In a file Shift+Enter breaks the line, and Enter starts nothing.
        press(&mut form, "Shift+Enter");
        assert_eq!(press(&mut form, "Enter"), None);
        assert_eq!(form.at(), Some(Spot::Agents));
        go_to(&mut form, Spot::Entry(1));
        press(&mut form, "Space");
        go_to(&mut form, Spot::GithubOwner);
        press(&mut form, "Right");
        go_to(&mut form, Spot::AuthorEmail);
        type_in(&mut form, "!");
        let mut plan = review().plan;
        plan.project_toml = format!("\n{}", plan.project_toml);
        plan.entries[1].commit = true;
        plan.author.email = "octo@acme.dev!".into();
        plan.github = Some(Github {
            owner: "octocat".into(),
            name: "acme-ai-setup".into(),
        });
        // The new repository goes under the same owner.
        plan.repos[2].from = RepoFrom::New {
            github: Some(Github {
                owner: "octocat".into(),
                name: "tools".into(),
            }),
        };
        let plan = Box::new(plan);
        assert_eq!(
            press(&mut form, "Enter"),
            Some(Outcome::Ask(Ask::Start { plan }))
        );
    }

    #[test]
    fn a_bad_author_or_no_github_stops_the_start() {
        let mut form = reviewing(review());
        form.review.as_mut().unwrap().email.set("octo");
        assert_eq!(press(&mut form, "Ctrl+Enter"), None);
        assert_eq!(form.at(), Some(Spot::AuthorEmail));
        assert!(form.error.is_some());
        let mut out = review();
        out.owners.clear();
        out.plan.github = None;
        out.plan.repos.clear();
        let mut form = reviewing(out);
        go_to(&mut form, Spot::Github);
        press(&mut form, "Space");
        assert!(!form.review.as_ref().unwrap().github);
        assert_eq!(form.error.as_deref(), Some(NO_OWNERS));
        assert!(
            press(&mut form, "Enter").is_some(),
            "without GitHub it goes"
        );
    }

    #[test]
    fn a_repository_found_is_never_committed_and_gitignore_follows_the_ticks() {
        let mut form = reviewing(review());
        assert!(!form.spots().contains(&Spot::Entry(2)));
        let ignored = |f: &Form| f.review.as_ref().unwrap().gitignore();
        assert_eq!(
            ignored(&form),
            ["/api/", "/web/", "/tools/", "/Timesheets/", "/old-app/"]
        );
        go_to(&mut form, Spot::Entry(1));
        press(&mut form, "Space");
        go_to(&mut form, Spot::Entry(0));
        press(&mut form, "Space");
        assert_eq!(
            ignored(&form),
            ["/api/", "/web/", "/tools/", "/docs/", "/old-app/"]
        );
    }

    #[test]
    fn what_was_edited_stays_when_the_folder_is_looked_at_again() {
        let mut form = reviewing(review());
        type_in(&mut form, "x");
        go_to(&mut form, Spot::Agents);
        type_in(&mut form, "y");
        go_to(&mut form, Spot::Entry(1));
        press(&mut form, "Space");
        assert_eq!(press(&mut form, "Esc"), None);
        assert_eq!(form.page, Page::Folder);
        assert!(press(&mut form, "Enter").is_some());
        let mut again = review();
        again.plan.project_toml = "name = \"Acme\"\n".into();
        form.came(Standing::Review(Box::new(again)));
        let r = form.review.as_mut().unwrap();
        assert!(r.agents.starts_with('y') && r.entries[1].commit);
        // Proposed anew, the file says so, and undo brings the edit back.
        assert_eq!(r.replaced, [".gerdr/project.toml"]);
        assert_eq!(&*r.toml, "name = \"Acme\"\n");
        let (undo, z) = crate::keys::hint_key("Ctrl+Z").unwrap();
        r.toml.key(&undo, z, z);
        assert!(r.toml.starts_with('x'));
    }

    #[test]
    fn a_failed_push_goes_on_with_a_pasted_url_and_another_step_without() {
        let mut form = Form::new(Kind::Setup, "acme", "Acme");
        form.came(failed(6));
        type_in(&mut form, "git@h:o/r.git");
        assert_eq!(
            press(&mut form, "Enter"),
            Some(Outcome::Ask(Ask::Continue {
                url: Some("git@h:o/r.git".into())
            }))
        );
        assert_eq!(press(&mut form, "Enter"), None, "asked once");
        // So does a new repository's on GitHub; a clone doesn't.
        form.came(failed(2));
        assert_eq!(form.spots(), [Spot::Url]);
        form.came(failed(1));
        assert!(form.spots().is_empty());
        // Or it is left as it is, for good.
        assert_eq!(
            press(&mut form, "Ctrl+Shift+Del"),
            Some(Outcome::Close { done: true })
        );
        assert_eq!(
            press(&mut form, "Enter"),
            Some(Outcome::Ask(Ask::Continue { url: None }))
        );
    }

    #[test]
    fn done_it_offers_the_files_then_the_project() {
        let done = |offer| Standing::Done {
            work: work(false, 8),
            offer,
        };
        let mut form = Form::new(Kind::Setup, "acme", "Acme");
        form.came(done(offer()));
        // Closed before an answer, the offer stays.
        assert_eq!(
            press(&mut form, "Esc"),
            Some(Outcome::Close { done: false })
        );
        press(&mut form, "Tab");
        press(&mut form, "Space");
        let Some(Outcome::Ask(Ask::Copy { files })) = press(&mut form, "Enter") else {
            panic!("it copies");
        };
        assert_eq!(files.len(), 2);
        assert_eq!(press(&mut form, "Ctrl+Alt+D"), None, "first the copy");
        form.came(done(Vec::new()));
        assert_eq!(
            press(&mut form, "Ctrl+Alt+D"),
            Some(Outcome::Draft("/srv/acme".into()))
        );
        assert_eq!(
            press(&mut form, "Enter"),
            Some(Outcome::Open("/srv/acme".into()))
        );
        assert_eq!(press(&mut form, "Esc"), Some(Outcome::Close { done: true }));
        let mut form = Form::new(Kind::Setup, "acme", "Acme");
        form.came(done(offer()));
        assert_eq!(
            press(&mut form, "Ctrl+Shift+Del"),
            Some(Outcome::Ask(Ask::Copy { files: Vec::new() }))
        );
    }

    #[test]
    fn at_work_esc_only_closes_and_a_setup_dropped_elsewhere_closes_it() {
        let mut form = Form::new(Kind::Setup, "acme", "Acme");
        form.came(Standing::Working(work(false, 2)));
        assert_eq!(press(&mut form, "Enter"), None);
        assert_eq!(
            press(&mut form, "Esc"),
            Some(Outcome::Close { done: false })
        );
        assert_eq!(
            form.came(Standing::Idle),
            Some(Outcome::Close { done: false })
        );
    }

    #[test]
    fn add_repository_clones_one_or_makes_one() {
        let home = PathBuf::from("/srv/acme");
        let mut form = Form::new(Kind::Add { home: home.clone() }, "acme", "Acme");
        assert_eq!(form.came(Standing::Idle), None);
        assert_eq!(press(&mut form, "Enter"), None);
        assert!(form.error.is_some());
        type_in(&mut form, "tools");
        go_to(&mut form, Spot::SourceGithub);
        press(&mut form, "Space");
        assert_eq!(press(&mut form, "Enter"), None, "an owner is missing");
        type_in(&mut form, "acme");
        let github = Some(Github {
            owner: "acme".into(),
            name: "tools".into(),
        });
        let made = repo("tools", RepoFrom::New { github });
        assert_eq!(
            press(&mut form, "Enter"),
            Some(Outcome::Ask(Ask::Add { home, repo: made }))
        );
        form.refused();
        form.source.set("acme/web");
        assert!(!form.spots().contains(&Spot::SourceOwner));
        assert!(matches!(
            press(&mut form, "Enter"),
            Some(Outcome::Ask(Ask::Add { repo, .. })) if repo.folder == "web"
        ));
    }

    #[test]
    fn closed_half_filled_it_opens_again_as_it_was() {
        let mut setup = HomeSetup::default();
        let form = setup.open(Kind::New, "", "");
        type_in(form, "Acme");
        setup.park();
        // Another project's is its own.
        assert_eq!(&*setup.open(Kind::Setup, "api", "Api").name, "Api");
        assert_eq!(&*setup.open(Kind::New, "", "").name, "Acme");
        assert!(setup.parked.is_empty());
        // Nothing typed, nothing kept.
        setup.open(Kind::Setup, "api", "Api");
        setup.park();
        assert_eq!(setup.parked.len(), 1);
    }

    #[test]
    fn a_click_does_what_the_key_does() {
        let size: Size<i32, Logical> = SIZE.into();
        let mut form = reviewing(review());
        let row = |form: &Form, spot| {
            (form.rows(size).iter())
                .position(|(s, _)| *s == Some(spot))
                .unwrap()
        };
        let i = row(&form, Spot::Entry(1));
        form.click(HomeSetupHit::Item(i), size);
        assert!(form.review.as_ref().unwrap().entries[1].commit);
        let i = row(&form, Spot::GithubOwner);
        form.click(HomeSetupHit::Choice(i, true), size);
        assert_eq!(form.review.as_ref().unwrap().owner, 0);
        assert!(matches!(
            form.click(HomeSetupHit::Button(1), size),
            Some(Outcome::Ask(Ask::Start { .. }))
        ));
        // Back, as Esc.
        assert_eq!(form.click(HomeSetupHit::Button(0), size), None);
        assert_eq!(form.page, Page::Folder);
    }

    #[test]
    fn how_it_ended_is_told_with_the_step_that_failed() {
        let (text, well) = ended(&failed(7), "Acme").unwrap();
        assert!(!well);
        assert_eq!(
            text,
            "Setting up Acme's home repository failed at \u{201c}Push to it\u{201d}"
        );
        assert_eq!(ended(&Standing::Working(work(false, 1)), "Acme"), None);
    }
}
