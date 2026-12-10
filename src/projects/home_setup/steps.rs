//! A home setup's steps, each safe to do again.

use std::path::{Component, Path, PathBuf};

use super::add::ignore_line;
use super::{Author, Github, Plan, RepoFrom, RepoPlan, Step, Work};
use crate::feature::{layout::FEATURES_DIR, ship::run_gh};
use crate::git::runner::{self, Identity, Reach};
use crate::projects::shared;

/// The home's other files, beside `shared::FILE`.
pub(super) const IGNORE: &str = ".gitignore";
pub(super) const AGENTS: &str = "AGENTS.md";
pub(super) const CLAUDE: &str = "CLAUDE.md";

/// In the config of a repository gerdr made: that it did.
const MADE: &str = "gerdr.setup";
/// In a repository's config: the GitHub repository gerdr made for it, or
/// the url the user gave. Nothing else is pushed to.
const PUSHES: &str = "gerdr.github";

/// What the files the review showed held then, as the user may have let
/// `Files` write over it.
pub(super) struct Shown {
    pub agents_md: String,
    pub project_toml: String,
}

/// Why `plan` can't be done; it comes from a client.
pub(super) fn check(plan: &Plan) -> Result<(), String> {
    if plan.name.trim().is_empty() {
        return Err("The project has no name".into());
    }
    home_ok(&plan.folder)?;
    repos_ok(&plan.repos)?;
    if let Some(github) = &plan.github {
        github_ok(github)?;
    }
    if let Some(why) = identity(&plan.author).problem() {
        return Err(why.into());
    }
    for entry in plan.entries.iter().filter(|e| e.commit) {
        let name = &entry.name;
        if !one_name(name) || written(name) || always_ignored(name) {
            return Err(format!("{name:?} can't be committed"));
        }
        if entry.repo || plan.repos.iter().any(|r| r.folder == *name) {
            return Err(holds(name));
        }
    }
    shared::parse(&plan.project_toml).map_err(|why| format!("{}: {why}", shared::FILE))?;
    Ok(())
}

/// Why `home` can't be a home's folder.
pub(super) fn home_ok(home: &Path) -> Result<(), String> {
    if !home.is_absolute() || home.components().any(|c| c == Component::ParentDir) {
        return Err(format!("{} isn't a whole path", home.display()));
    }
    if home.parent().is_none() || Some(home) == crate::home_dir().as_deref() {
        return Err(format!("{} can't be a home repository", home.display()));
    }
    Ok(())
}

/// Why a home can't hold `repos`.
pub(super) fn repos_ok(repos: &[RepoPlan]) -> Result<(), String> {
    for (n, repo) in repos.iter().enumerate() {
        let folder = &repo.folder;
        if !one_name(folder) || folder.starts_with('-') || written(folder) || always_ignored(folder)
        {
            return Err(format!("{folder:?} can't be a repository's folder"));
        }
        if repos[..n].iter().any(|r| r.folder == *folder) {
            return Err(format!("Two repositories have the folder {folder}"));
        }
        match &repo.from {
            RepoFrom::Here { .. } => {}
            RepoFrom::Clone { url } => url_ok(url)?,
            RepoFrom::New { github } => github.as_ref().map_or(Ok(()), github_ok)?,
        }
    }
    Ok(())
}

/// Whether `name` is of something right in a folder.
fn one_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(_)))
        && parts.next().is_none()
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

/// Whether the setup itself writes `name` in the home.
pub(super) fn written(name: &str) -> bool {
    [".git", ".gerdr", IGNORE, AGENTS, CLAUDE].contains(&name)
}

/// Whether every home ignores `name`.
pub(super) fn always_ignored(name: &str) -> bool {
    name == FEATURES_DIR || name.starts_with(".env")
}

/// Why git can't be given `url`.
pub(super) fn url_ok(url: &str) -> Result<(), String> {
    let plain = !url.starts_with('-') && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    // `a::b` has git run a program.
    if plain && !url.contains("::") && (url.contains(':') || url.starts_with('/') || short_url(url))
    {
        return Ok(());
    }
    Err(format!("{url:?} isn't a repository's url nor owner/name"))
}

fn github_ok(github: &Github) -> Result<(), String> {
    let slug = slug(github);
    match short_url(&slug) {
        true => Ok(()),
        false => Err(format!("{slug:?} isn't a GitHub owner/name")),
    }
}

/// Whether `url` is GitHub's `owner/name`.
fn short_url(url: &str) -> bool {
    let word = |s: &str, more: &str| {
        !s.is_empty()
            && !s.starts_with(['-', '.'])
            && (s.chars()).all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    (url.split_once('/')).is_some_and(|(owner, name)| word(owner, "-_") && word(name, "-_."))
}

pub(super) fn slug(github: &Github) -> String {
    format!("{}/{}", github.owner, github.name)
}

/// The url git takes for `url`, which may be GitHub's `owner/name`: over
/// ssh when `gh` is set to it.
pub(super) fn full_url(url: &str, gh: &str) -> String {
    if !short_url(url) {
        return url.to_owned();
    }
    let name = url.strip_suffix(".git").unwrap_or(url);
    // Not set, or no gh: https, as gh itself does.
    let ssh = run_gh(gh, Path::new("/"), &["config", "get", "git_protocol"])
        .is_ok_and(|protocol| protocol.trim() == "ssh");
    match ssh {
        true => format!("git@github.com:{name}.git"),
        false => format!("https://github.com/{name}.git"),
    }
}

/// `url` as others may see it: no user or token in it.
pub(super) fn public_url(url: &str) -> String {
    for scheme in ["https://", "http://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            let host = rest.split('/').next().unwrap_or(rest);
            if let Some((_, bare)) = host.rsplit_once('@') {
                return format!("{scheme}{bare}{}", &rest[host.len()..]);
            }
        }
    }
    url.to_owned()
}

/// The `origin` of the repository at `dir`, as its config has it.
pub(super) fn origin(dir: &Path) -> Option<String> {
    config(dir, "remote.origin.url")
}

/// Value `key` of the config of the repository whose top is `dir`.
fn config(dir: &Path, key: &str) -> Option<String> {
    // git would look above it for one.
    if !dir.join(".git").exists() {
        return None;
    }
    let value = runner::read(dir, &["config", "--local", "--get", key])?;
    Some(value.trim().to_owned()).filter(|v| !v.is_empty())
}

/// A setup's steps for `plan`, none done.
pub(super) fn of(plan: &Plan) -> Vec<(Step, bool)> {
    let mut steps = vec![Step::Init];
    steps.extend(plan.repos.iter().map(|r| Step::Repo(r.folder.clone())));
    steps.extend([Step::Files, Step::Commit, Step::Settings]);
    if plan.github.is_some() {
        steps.extend([Step::Github, Step::Push]);
    }
    steps.into_iter().map(|step| (step, false)).collect()
}

/// Do `step` of `work`, but `Settings`, the daemon's own. `shown`: what
/// the review showed, the first time.
pub(super) fn run(work: &Work, step: &Step, gh: &str, shown: Option<&Shown>) -> Result<(), String> {
    let plan = &work.plan;
    let home = plan.folder.as_path();
    match step {
        Step::Init => init(home),
        Step::Repo(folder) => match plan.repos.iter().find(|r| r.folder == *folder) {
            Some(repo) => make_repo(plan, repo, gh),
            None => Err(format!("No repository {folder} in the plan")),
        },
        Step::Files if work.add => plan.repos.iter().try_for_each(|repo| {
            let url = origin(&home.join(&repo.folder)).map(|url| public_url(&url));
            super::add::edit(home, &repo.folder, url.as_deref())
        }),
        Step::Files => files(plan, shown),
        Step::Commit => commit(plan),
        Step::Github => match &plan.github {
            Some(github) => make_github(home, github, gh),
            None => Ok(()),
        },
        Step::Push => push(home),
        Step::Settings => Ok(()),
    }
}

fn init(home: &Path) -> Result<(), String> {
    make_dir(home)?;
    if home.join(".git").exists() {
        // One with no commit is this setup's, cut off, or as good as.
        return match runner::head_oid(home) {
            Some(_) => Err(format!("{} is a git repository already", home.display())),
            None => Ok(()),
        };
    }
    runner::run(home, &["init", "-q", "-b", "main"], Reach::Local)?;
    Ok(())
}

fn make_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("Couldn't make {}: {err}", dir.display()))
}

/// Clone or make `repo` in the home. Both are done in the home's git
/// folder, which is gerdr's own, and moved to their place whole.
fn make_repo(plan: &Plan, repo: &RepoPlan, gh: &str) -> Result<(), String> {
    let home = plan.folder.as_path();
    let at = home.join(&repo.folder);
    let there = at.symlink_metadata().is_ok();
    let taken = || Err(format!("{} is there already", at.display()));
    let making = home.join(".git/gerdr-setup");
    let tmp = || -> Result<PathBuf, String> {
        // By process: a git left by a daemon that was killed may still write
        // in that one's.
        let dir = making.join(std::process::id().to_string());
        make_dir(&dir)?;
        let tmp = dir.join(&repo.folder);
        match std::fs::remove_dir_all(&tmp) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("Couldn't remove {}: {err}", tmp.display()))
            }
            _ => Ok(tmp),
        }
    };
    let place = |tmp: &Path| {
        std::fs::rename(tmp, &at)
            .map_err(|err| format!("Couldn't make {}: {err}", at.display()))?;
        if let Err(err) = std::fs::remove_dir_all(&making) {
            tracing::warn!("home setup: removing {}: {err}", making.display());
        }
        Ok(())
    };
    match &repo.from {
        RepoFrom::Here { .. } if at.join(".git").exists() => Ok(()),
        RepoFrom::Here { .. } => Err(format!("{} is no repository any more", at.display())),
        RepoFrom::Clone { url } => {
            let url = full_url(url, gh);
            if there {
                return match origin(&at) == Some(url) {
                    true => Ok(()),
                    false => taken(),
                };
            }
            let tmp = tmp()?;
            // Run above the home: a clone takes long, and the home's turn
            // isn't its to keep.
            let dir = home.parent().unwrap_or(home);
            let to = tmp.to_string_lossy();
            runner::run(dir, &["clone", "-q", "--", &url, &to], Reach::Clone)?;
            place(&tmp)
        }
        RepoFrom::New { github } => {
            if !there {
                let tmp = tmp()?;
                make_dir(&tmp)?;
                let git = |args: &[&str]| runner::run(&tmp, args, Reach::Local);
                git(&["init", "-q", "-b", "main"])?;
                git(&["config", MADE, "true"])?;
                write(&tmp.join("README.md"), &format!("# {}\n", repo.folder))?;
                author(&tmp, plan)?;
                git(&["add", "--", "README.md"])?;
                git(&["commit", "-q", "-m", "First commit"])?;
                place(&tmp)?;
            } else if config(&at, MADE).is_none() {
                return taken();
            }
            match github {
                Some(github) => {
                    make_github(&at, github, gh)?;
                    push(&at)
                }
                None => Ok(()),
            }
        }
    }
}

fn identity(author: &Author) -> Identity {
    Identity {
        name: author.name.clone(),
        email: author.email.clone(),
    }
}

/// Have `plan`'s author commit in `dir`, in its own config only; for a
/// repository added, the home's.
fn author(dir: &Path, plan: &Plan) -> Result<(), String> {
    let mut who = identity(&plan.author);
    if who.problem().is_some() {
        who = runner::guess_identity(std::slice::from_ref(&plan.folder), &[]);
    }
    runner::set_identity(&[dir.to_owned()], false, &who)
}

/// Make the private GitHub repository `github` for the one in `dir`, and
/// its `origin`. One of that name there already is never taken: gh fails.
fn make_github(dir: &Path, github: &Github, gh: &str) -> Result<(), String> {
    if config(dir, PUSHES).is_some() {
        return Ok(());
    }
    let slug = slug(github);
    let out = run_gh(gh, dir, &["repo", "create", &slug, "--private"]).map_err(|why| {
        format!(
            "Couldn't make {slug} on GitHub: {why}. Make an empty private repository yourself \
             and paste its url to go on"
        )
    })?;
    let url = match out.lines().map(str::trim).rfind(|l| !l.is_empty()) {
        Some(url) => match url.strip_prefix("https://github.com/") {
            Some(slug) => full_url(slug, gh),
            None => url.to_owned(),
        },
        None => full_url(&slug, gh),
    };
    set_origin(dir, &url, &slug)
}

/// Make `url` the `origin` of `dir`, to be pushed to, as `why` says.
fn set_origin(dir: &Path, url: &str, why: &str) -> Result<(), String> {
    let verb = match origin(dir) {
        Some(_) => "set-url",
        None => "add",
    };
    runner::run(dir, &["remote", verb, "--", "origin", url], Reach::Local)?;
    // Last: without it, nothing is pushed.
    runner::run(dir, &["config", PUSHES, why], Reach::Local)?;
    Ok(())
}

fn push(dir: &Path) -> Result<(), String> {
    if config(dir, PUSHES).is_none() {
        return Err(format!(
            "gerdr made no GitHub repository for {}: paste the url of one to push to",
            dir.display()
        ));
    }
    runner::push(dir, Some("origin"), false)?;
    Ok(())
}

/// Have `work`, whose next step failed, push to `url`, which the user
/// made, in place of a repository gerdr couldn't make.
pub(super) fn take_url(work: &mut Work, url: &str) -> Result<(), String> {
    url_ok(url)?;
    let home = work.plan.folder.clone();
    let next = work.steps.iter_mut().find(|(_, done)| !done);
    let Some((step, done)) = next else {
        return Err("Nothing is left to push".into());
    };
    match step {
        Step::Github | Step::Push => {
            set_origin(&home, url, url)?;
            *done |= *step == Step::Github;
        }
        Step::Repo(folder) if is_on_github(&work.plan, folder) => {
            let at = home.join(&*folder);
            if config(&at, MADE).is_none() {
                return Err(format!("{folder} isn't made yet: go on with no url"));
            }
            set_origin(&at, url, url)?;
            work.plan.project_toml = with_url(&work.plan.project_toml, folder, url)?;
        }
        _ => return Err("This step takes no url: go on with none".into()),
    }
    Ok(())
}

fn is_on_github(plan: &Plan, folder: &str) -> bool {
    (plan.repos.iter())
        .any(|r| r.folder == folder && matches!(r.from, RepoFrom::New { github: Some(_) }))
}

/// The shared file `plan` writes, its new GitHub repositories at the urls
/// they get: the user may have picked another owner than was proposed.
pub(super) fn with_new_urls(plan: &Plan, gh: &str) -> Result<String, String> {
    let mut text = plan.project_toml.clone();
    for repo in &plan.repos {
        if let RepoFrom::New { github: Some(new) } = &repo.from {
            text = with_url(&text, &repo.folder, &full_url(&slug(new), gh))?;
        }
    }
    Ok(text)
}

/// The shared file `text` with repository `folder` at `url`.
fn with_url(text: &str, folder: &str, url: &str) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|err| format!("{err}"))?;
    let repos = doc.get_mut("repo").and_then(|r| r.as_array_of_tables_mut());
    for repo in repos.into_iter().flat_map(|r| r.iter_mut()) {
        if repo.get("folder").and_then(|f| f.as_str()) == Some(folder) {
            repo["url"] = toml_edit::value(public_url(url));
        }
    }
    Ok(doc.to_string())
}

/// The home's `.gitignore`: what it holds already, then what `plan` adds.
pub(super) fn gitignore(existing: &str, plan: &Plan) -> String {
    let mut lines: Vec<String> = (plan.repos.iter())
        .map(|r| format!("{}/", ignore_line(&r.folder)))
        .collect();
    lines.push(format!("/{FEATURES_DIR}/"));
    lines.push(".env*".into());
    for entry in plan.entries.iter().filter(|e| !e.commit) {
        let end = if entry.dir { "/" } else { "" };
        lines.push(format!("{}{end}", ignore_line(&entry.name)));
    }
    let mut text = existing.to_owned();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for line in lines {
        if !existing.lines().any(|l| l == line) {
            text.push_str(&line);
            text.push('\n');
        }
    }
    text
}

fn files(plan: &Plan, shown: Option<&Shown>) -> Result<(), String> {
    let home = plan.folder.as_path();
    make_dir(&home.join(".gerdr"))?;
    let ignore = read(&home.join(IGNORE))?.unwrap_or_default();
    let ignored = gitignore(&ignore, plan);
    put(home, IGNORE, &ignored, Some(&ignore))?;
    let toml = shown.map(|s| s.project_toml.as_str());
    put(home, shared::FILE, &plan.project_toml, toml)?;
    let agents = shown.map(|s| s.agents_md.as_str());
    put(home, AGENTS, &plan.agents_md, agents)?;
    if home.join(CLAUDE).symlink_metadata().is_err() {
        write(&home.join(CLAUDE), "@AGENTS.md\n")?;
    }
    Ok(())
}

/// Write the home's file `name`, unless it holds other than it did when
/// `shown`.
fn put(home: &Path, name: &str, text: &str, shown: Option<&str>) -> Result<(), String> {
    let path = home.join(name);
    let now = read(&path)?;
    if now.as_deref() == Some(text) {
        return Ok(());
    }
    if path.is_symlink() {
        return Err(format!("{name} is a link: gerdr doesn't write over it"));
    }
    if let (Some(now), Some(shown)) = (now, shown)
        && now != shown
    {
        return Err(format!(
            "{name} changed since the review: going on writes the reviewed text over it"
        ));
    }
    write(&path, text)
}

/// What file `path` holds, none while it isn't there.
pub(super) fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("Couldn't read {}: {err}", path.display())),
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|err| format!("Couldn't write {}: {err}", path.display()))
}

/// The home's first commit: the files written and the entries ticked, each
/// by its name.
fn commit(plan: &Plan) -> Result<(), String> {
    let home = plan.folder.as_path();
    author(home, plan)?;
    let ours = [IGNORE, shared::FILE, AGENTS, CLAUDE];
    let mut add = vec!["--literal-pathspecs", "add", "-f", "--"];
    add.extend(ours);
    runner::run(home, &add, Reach::Local)?;
    let mut entries = Vec::new();
    for entry in plan.entries.iter().filter(|e| e.commit) {
        let (name, path) = (entry.name.as_str(), home.join(&entry.name));
        if super::found::holds_repo(&path) {
            return Err(holds(name));
        }
        if path.symlink_metadata().is_err() {
            continue;
        }
        // The user's own ignore rules are over a tick: git would refuse.
        if runner::read(home, &["check-ignore", "-q", "--", name]).is_some() {
            tracing::warn!("home setup: {} is ignored: not committed", path.display());
            continue;
        }
        entries.push(name);
    }
    if !entries.is_empty() {
        let mut add = vec!["--literal-pathspecs", "add", "--"];
        add.extend(&entries);
        runner::run(home, &add, Reach::Local)?;
    }
    // Committed already, or an empty folder: git takes no such path.
    let mut paths = Vec::new();
    for path in ours.into_iter().chain(entries) {
        let args = [
            "--literal-pathspecs",
            "diff",
            "--cached",
            "--name-only",
            "--",
            path,
        ];
        if !runner::run(home, &args, Reach::Read)?.is_empty() {
            paths.push(path);
        }
    }
    if paths.is_empty() {
        return Ok(());
    }
    let message = "Set up the home repository";
    let mut args = vec![
        "--literal-pathspecs",
        "commit",
        "-q",
        "-m",
        message,
        "--only",
        "--",
    ];
    args.extend(paths);
    runner::run(home, &args, Reach::Local)?;
    Ok(())
}

fn holds(name: &str) -> String {
    format!("{name} holds a repository, or too much to look through: it can't be committed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::home_setup::Entry;
    use crate::projects::hooks::tests::TempDir;

    #[test]
    fn what_is_not_ticked_is_ignored_whatever_its_name() {
        let tmp = TempDir::new();
        let home = tmp.0.as_path();
        let names = [
            "a b",
            "st*r",
            "[x]",
            "!bang",
            "#hash",
            "back\\slash",
            "end ",
            "new\nline",
        ];
        runner::run(home, &["init", "-q"], Reach::Local).unwrap();
        for name in names {
            std::fs::write(home.join(name), "").unwrap();
        }
        std::fs::write(home.join("star"), "").unwrap();
        let mut plan = plan(home);
        plan.entries = (names.iter())
            .map(|name| Entry {
                name: (*name).into(),
                dir: false,
                commit: false,
                repo: false,
            })
            .collect();
        let text = gitignore("node_modules", &plan);
        assert!(text.starts_with("node_modules\n/api/\n/.features/\n.env*\n"));
        assert_eq!(gitignore(&text, &plan), text);
        std::fs::write(home.join(IGNORE), text).unwrap();
        let left = runner::read(home, &["status", "--porcelain", "-z"]).unwrap();
        assert_eq!(left, "?? .gitignore\0?? star\0");
    }

    fn plan(home: &Path) -> Plan {
        Plan {
            name: "Shop".into(),
            folder: home.into(),
            repos: vec![RepoPlan {
                folder: "api".into(),
                from: RepoFrom::New { github: None },
            }],
            entries: Vec::new(),
            project_toml: "name = \"Shop\"\n".into(),
            agents_md: String::new(),
            author: Author {
                name: "T".into(),
                email: "t@t".into(),
            },
            github: None,
        }
    }

    #[test]
    fn a_plan_that_reaches_out_of_the_home_is_refused() {
        let good = plan(Path::new("/w/shop"));
        assert_eq!(check(&good), Ok(()));
        for folder in ["shop", "/w/../etc", "/"] {
            let plan = Plan {
                folder: folder.into(),
                ..good.clone()
            };
            assert!(check(&plan).is_err(), "{folder}");
        }
        let bad = [
            "",
            ".",
            "..",
            "a/b",
            "/a",
            "-a",
            ".git",
            ".features",
            ".gerdr",
            "a/",
            ".env",
        ];
        for folder in bad {
            let mut plan = good.clone();
            plan.repos[0].folder = folder.into();
            assert!(check(&plan).is_err(), "{folder}");
            let mut plan = good.clone();
            plan.entries.push(Entry {
                name: folder.into(),
                dir: true,
                commit: true,
                repo: false,
            });
            // A dash is fine in a name git is given after `--`.
            assert_eq!(check(&plan).is_ok(), folder == "-a", "{folder}");
        }
        for url in [
            "",
            "--upload-pack=x",
            "ext::sh -c x",
            "ext::x",
            "a b",
            "../api",
            "x",
        ] {
            let mut plan = good.clone();
            plan.repos[0].from = RepoFrom::Clone { url: url.into() };
            assert!(check(&plan).is_err(), "{url}");
        }
        for url in ["o/r", "git@h:o/r.git", "https://h/o/r", "/srv/r.git"] {
            let mut plan = good.clone();
            plan.repos[0].from = RepoFrom::Clone { url: url.into() };
            assert_eq!(check(&plan), Ok(()), "{url}");
        }
        let mut plan = good;
        plan.project_toml = "nme = 1".into();
        assert!(check(&plan).is_err());
    }

    #[test]
    fn a_url_is_shared_with_no_token_in_it() {
        let public = |url: &str| public_url(url);
        assert_eq!(public("https://me:tok@h/o/r"), "https://h/o/r");
        assert_eq!(public("https://h/o/r@2"), "https://h/o/r@2");
        assert_eq!(public("git@h:o/r"), "git@h:o/r");
    }
}
