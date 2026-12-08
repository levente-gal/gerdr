//! Starting the review of a GitHub pull request (see `feature::pr`): from a
//! pull request's chip on the GitHub card, its inbox item, or its page.
//! Its record is a feature's, so it shows, opens and goes through its
//! stages as one does.

use std::path::PathBuf;

use crate::{
    Gerdr,
    feature::{self, Feature, Status, layout, pr, store},
    features::{Busy, Done, Job, pr::change::PrChange},
    github::ci,
};

impl crate::features::Features {
    /// The open review of pull request `slug#number` of `host` in project
    /// `project`, by its slug.
    pub(crate) fn pr_review_of(
        &self,
        project: &str,
        host: &str,
        slug: &str,
        number: u64,
    ) -> Option<String> {
        let all = self.all.get(project)?;
        (all.iter())
            .filter(|f| f.status == Status::Open)
            .find(|f| {
                f.pulls().iter().any(|p| {
                    p.number == number
                        && p.host.eq_ignore_ascii_case(host)
                        && p.slug.eq_ignore_ascii_case(slug)
                })
            })
            .map(|f| f.slug.clone())
    }
}

impl Gerdr {
    /// See `Features::pr_review_of`.
    pub(crate) fn pr_review_of(
        &self,
        project: &str,
        host: &str,
        slug: &str,
        number: u64,
    ) -> Option<String> {
        self.engine
            .view
            .features
            .pr_review_of(project, host, slug, number)
    }

    /// Review the pull request whose page is `url` in the open project:
    /// open its review if it has one, else the review dialog from
    /// workspace `at`'s folder (else the focused one's, else the project's
    /// first workspace's), it picked once listed, to pick the reviewer and
    /// any pull requests going with it.
    pub(crate) fn start_pr_review(&mut self, at: Option<usize>, url: &str) {
        let Some((host, slug, number)) = ci::pull_request_of(url) else {
            return self.show_warning(format!("{url} isn't a pull request"));
        };
        if let Some(id) = self.project.clone()
            && let Some(open) = self
                .engine
                .view
                .features
                .pr_review_of(&id, &host, &slug, number)
        {
            return self.open_feature(&id, &open);
        }
        let from = self.dialog_from(at);
        self.open_dialog(from, Some((host, slug, number)));
    }

    /// Review `slug` was titled `title` from `old`: its workspace follows,
    /// unless the user named it.
    pub(crate) fn review_retitled(&mut self, slug: &str, old: &str, title: &str) {
        if old.is_empty() || old == title {
            return;
        }
        let named: Vec<usize> = (0..self.workspaces.len())
            .filter(|&w| self.workspaces[w].name == old)
            .filter(|&w| self.workspace_feature(w).is_some_and(|g| g.slug == slug))
            .collect();
        for w in named {
            self.rename_workspace(w, title.to_owned());
        }
    }

    /// Why review `f`'s pull requests can't change now, if they can't.
    pub(crate) fn review_refusal(&self, f: &Feature) -> Option<String> {
        let title = &f.title;
        if f.status != Status::Open
            || f.writer.is_some()
            || f.marks.contains_key(&feature::Stage::Ship)
        {
            return Some(format!(
                "\u{201c}{title}\u{201d} can't change its pull requests now"
            ));
        }
        self.feature_busy(&f.project, &f.slug)
            .then(|| format!("\u{201c}{title}\u{201d} is busy; try again once it is done"))
    }
}

impl crate::flow::engine::Engine {
    /// Why review `f`'s pull requests can't change now, if they can't.
    fn review_refused(&self, f: &Feature) -> Option<String> {
        let title = &f.title;
        if f.status != Status::Open
            || f.writer.is_some()
            || f.marks.contains_key(&feature::Stage::Ship)
        {
            return Some(format!(
                "\u{201c}{title}\u{201d} can't change its pull requests now"
            ));
        }
        self.feature_busy(&f.project, &f.slug)
            .then(|| format!("\u{201c}{title}\u{201d} is busy; try again once it is done"))
    }

    /// Title review `slug` `title`, logged and saved; a desktop's workspace
    /// follows, unless the user named it.
    fn retitle_review(&mut self, project: &str, slug: &str, title: &str) {
        let change = PrChange::Title {
            title: title.to_owned(),
        };
        let old: String = self.pr_changed(project, slug, change);
        self.review_retitled(slug, &old, title);
    }

    fn review_retitled(&mut self, slug: &str, old: &str, title: &str) {
        self.out.push(crate::flow::engine::Effect::ReviewRetitled {
            slug: slug.to_owned(),
            old: old.to_owned(),
            title: title.to_owned(),
        });
    }

    /// Repositories `keys` of review `slug` lost their pull requests: a
    /// desktop takes them out, asking first when that would lose work.
    fn ask_drop_repos(&mut self, project: &str, slug: &str, keys: Vec<String>) {
        self.out.push(crate::flow::engine::Effect::DropRepos {
            project: project.to_owned(),
            slug: slug.to_owned(),
            keys,
        });
    }

    /// Review the pull requests `picks` of project `project` as one, off
    /// the thread: of the repositories of `root` and of the linked projects
    /// `links`, titled `title` (empty: after the first pull request), its AI
    /// review started by `reviewer` if picked.
    pub(crate) fn start_review_of(
        &mut self,
        project: String,
        root: layout::Root,
        links: Vec<layout::LinkSpec>,
        picks: Vec<Pick>,
        title: String,
        reviewer: Option<String>,
    ) {
        let taken: Vec<String> = (self.view.features.all.get(&project).into_iter().flatten())
            .chain(
                self.view
                    .features
                    .viewed
                    .get(&project)
                    .into_iter()
                    .flatten(),
            )
            .map(|f| f.slug.clone())
            .collect();
        let heads: Vec<(u64, &str)> = picks
            .iter()
            .map(|p| (p.number, p.head_ref.as_str()))
            .collect();
        let feature_slug = free_slug(&pr::slug_for(&heads), &taken);
        let numbers = numbers_of(&picks);
        let busy = Busy {
            project: project.clone(),
            slug: feature_slug.clone(),
            job: Job::Create,
            repo: None,
            what: format!("Starting the review of {numbers}"),
        };
        self.feature_work(Some(busy), move |_| {
            let made = make_review(&project, &root, &links, &picks, &title, &feature_slug)
                .map(|(feature, ignores)| (reviewed_by(feature, reviewer), ignores));
            Done::PrReview {
                project,
                slug: feature_slug,
                numbers,
                result: made.map(Box::new),
            }
        });
    }

    /// Change the pull requests review `slug` of project `project` holds to
    /// `picks`, of the repositories of `root` and linked projects `links`,
    /// as the review dialog has them: those new are added off the thread,
    /// then those left out go (see `check_remove_repos`), asking first when
    /// that would lose work. A `title` given titles it so.
    pub(crate) fn change_pulls(
        &mut self,
        project: String,
        slug: String,
        root: layout::Root,
        links: Vec<layout::LinkSpec>,
        picks: Vec<Pick>,
        title: String,
    ) {
        let Some(mut f) = self.feature(&project, &slug).cloned() else {
            return self.show_warning("That review is gone".into());
        };
        if let Some(why) = self.review_refused(&f) {
            return self.show_warning(why);
        }
        let title = title.trim();
        let retitled = !title.is_empty() && title != f.title;
        if retitled {
            self.retitle_review(&project, &slug, title);
            f.title = title.to_owned();
        }
        let (adds, drops) = match pull_changes(&f, &picks) {
            Ok(changes) => changes,
            Err(why) => return self.show_warning(why),
        };
        if adds.is_empty() && drops.is_empty() {
            return match retitled {
                true => self.show_success(format!("The review is \u{201c}{}\u{201d} now", f.title)),
                false => self.show_notice(format!(
                    "\u{201c}{}\u{201d} holds those pull requests already",
                    f.title
                )),
            };
        }
        if adds.is_empty() {
            return self.ask_drop_repos(&project, &slug, drops);
        }
        let numbers = numbers_of(&adds);
        let busy = Busy {
            project: project.clone(),
            slug: slug.clone(),
            job: Job::Link,
            repo: None,
            what: format!("Adding {numbers} to \u{201c}{}\u{201d}", f.title),
        };
        self.feature_work(Some(busy), move |_| {
            let added = add_pulls(&f, &root, &links, &adds);
            Done::ReviewAdded {
                project,
                slug,
                drops,
                result: added.map(Box::new),
            }
        });
    }

    /// Pull requests were added to review `slug`, or not: kept, its brief
    /// told of them, those of the user's set up; then `drops` go.
    pub(crate) fn review_added(
        &mut self,
        project: &str,
        slug: &str,
        drops: Vec<String>,
        result: Result<Box<Added>, String>,
    ) {
        let ((made, repos), all) = match result {
            Ok(added) => *added,
            Err(why) => {
                tracing::warn!("adding pull requests to {project}/{slug}: {why}");
                return self.show_error(format!("Couldn't add the pull requests: {why}"));
            }
        };
        let pulls = all.iter().map(|d| d.pull.clone()).collect();
        let change = PrChange::Added { made, repos, pulls };
        let (old, title): (String, String) = self.pr_changed(project, slug, change);
        self.review_retitled(slug, &old, &title);
        // Not kept: the daemon's refusal said why.
        if title.is_empty() {
            return;
        }
        let data = store::dir(None, project, slug);
        let brief = feature::artifacts::path(&data, feature::Stage::Discover)
            .unwrap_or_else(|| data.join("brief.md"));
        // One left out and picked again is in it already.
        let had = std::fs::read_to_string(&brief).unwrap_or_default();
        let new: Vec<pr::Details> = (all.iter())
            .filter(|d| !had.contains(&format!("]({})", d.pull.url)))
            .cloned()
            .collect();
        if !new.is_empty() {
            let more = format!("\n{}", pr::briefs(&new));
            let appended = std::fs::OpenOptions::new()
                .append(true)
                .open(&brief)
                .and_then(|mut file| std::io::Write::write_all(&mut file, more.as_bytes()));
            if let Err(err) = appended {
                tracing::warn!("adding to the brief {}: {err}", brief.display());
            }
        }
        let numbers: Vec<String> = all.iter().map(|d| format!("#{}", d.pull.number)).collect();
        self.show_success(format!(
            "\u{201c}{title}\u{201d} reviews {} too",
            numbers.join(", ")
        ));
        self.probe_feature(project, slug);
        self.rebuild_feature_graphs(project, slug);
        // Someone else's code runs only when asked, as when it was made.
        let ours: Vec<String> = (all.iter())
            .filter(|d| d.pull.works_here())
            .map(|d| d.pull.repo.clone())
            .collect();
        if !ours.is_empty() {
            self.start_setup_of(&project, &slug, Some(ours));
        }
        if !drops.is_empty() {
            self.ask_drop_repos(project, slug, drops);
        }
    }

    /// The review of pull requests `numbers` (`#12, #14`) was made as
    /// `slug`, or not: keep it, show it and set it up.
    pub(crate) fn pr_review_made(
        &mut self,
        project: String,
        slug: String,
        numbers: String,
        result: Result<Box<(Feature, Vec<PathBuf>)>, String>,
    ) {
        let (feature, ignores) = match result {
            Ok(made) => *made,
            Err(why) => {
                tracing::warn!("starting the review of {numbers} in {project}: {why}");
                return self.show_error(format!("Couldn't start the review of {numbers}: {why}"));
            }
        };
        let text = crate::features::created_text(&feature.title, &feature.root, &ignores);
        self.view.features.docs_linked.remove(&feature.dir);
        if !self.create_review(&project, feature) {
            return;
        }
        self.out.push(crate::flow::engine::Effect::OpenReview {
            project: project.clone(),
            slug: slug.clone(),
        });
        // Someone else's code runs only when asked: a setup runs its install
        // scripts, as its checks run its tests.
        let theirs = self
            .feature(&project, &slug)
            .is_some_and(Feature::posts_review);
        match theirs {
            true => self.show_success(
                format!("{text} \u{b7} not set up: that would run the code of {numbers}; set it up (Ctrl+Shift+U) once you trust it"),
            ),
            false => {
                self.show_success(text);
                self.start_setup_of(&project, &slug, None);
            }
        }
        self.refresh_feature_graphs(&project, &slug, true);
    }
}

/// `base`, or the first of `base-2`, `base-3`… that no feature in `taken`
/// has: two repositories of a project can each have a pull request 12.
fn free_slug(base: &str, taken: &[String]) -> String {
    (1..)
        .map(|k| match k {
            1 => base.to_owned(),
            k => format!("{base}-{k}"),
        })
        .find(|s| !taken.contains(s))
        .unwrap_or_else(|| base.to_owned())
}

/// A pull request picked for a review: the repository it is of (the
/// linked project's id, `None` for the home one, and its name), that
/// repository's main worktree, and the pull request.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pick {
    pub project: Option<String>,
    pub repo: String,
    pub main: PathBuf,
    pub host: String,
    pub slug: String,
    pub number: u64,
    /// Its head branch, as listed: for the review's slug.
    pub head_ref: String,
}

/// What turning review `f`'s pull requests into `picks` adds, and which
/// repositories it takes out (by key); or why it can't in one go: a
/// repository's pull request swapped for another.
fn pull_changes(f: &Feature, picks: &[Pick]) -> Result<(Vec<Pick>, Vec<String>), String> {
    let key_of = |p: &Pick| feature::repo_key(p.project.as_deref(), &p.repo);
    let has = |key: &str, number: u64| f.pull_of(key).is_some_and(|p| p.number == number);
    let adds: Vec<Pick> = (picks.iter())
        .filter(|p| !has(&key_of(p), p.number))
        .cloned()
        .collect();
    let drops: Vec<String> = (f.repos.iter())
        .map(feature::Repo::key)
        .filter(|key| f.pull_of(key).is_some())
        .filter(|key| {
            !picks
                .iter()
                .any(|p| key_of(p) == *key && has(key, p.number))
        })
        .collect();
    if let Some(pick) = adds.iter().find(|p| drops.contains(&key_of(p))) {
        let had = f.pull_of(&key_of(pick)).map_or(0, |p| p.number);
        return Err(format!(
            "{} is on #{had}: leave it out first, then pick #{}",
            pick.repo, pick.number
        ));
    }
    Ok((adds, drops))
}

/// Take the sections of the pull requests whose pages are `urls` out of
/// review `slug`'s brief: they were left out of it.
pub(crate) fn brief_drops(project: &str, slug: &str, urls: &[String]) {
    if urls.is_empty() {
        return;
    }
    let data = store::dir(None, project, slug);
    let brief = feature::artifacts::path(&data, feature::Stage::Discover)
        .unwrap_or_else(|| data.join("brief.md"));
    let Ok(mut text) = std::fs::read_to_string(&brief) else {
        return;
    };
    let had = text.clone();
    for url in urls {
        if let Some(less) = pr::brief_without(&text, url) {
            text = less;
        }
    }
    if text != had
        && let Err(err) = crate::projects::write_atomic(&brief, text.as_bytes())
    {
        tracing::warn!("taking pull requests out of {}: {err}", brief.display());
    }
}

/// What adding pull requests to a review made, and what was read of them.
pub(crate) type Added = (layout::MoreLinked, Vec<pr::Details>);

/// Add the pull requests `adds` to review `f`, of the repositories of
/// `root` and linked projects `links`: read, each open, and their worktrees
/// made. Off the thread.
fn add_pulls(
    f: &Feature,
    root: &layout::Root,
    links: &[layout::LinkSpec],
    adds: &[Pick],
) -> Result<Added, String> {
    let mut all = Vec::new();
    for pick in adds {
        let mut details = pr::read(&pick.main, &pick.host, &pick.slug, pick.number)?;
        if !details.is_open() {
            let state = details.state.to_ascii_lowercase();
            return Err(format!("#{} is {state}", pick.number));
        }
        details.pull.repo = feature::repo_key(pick.project.as_deref(), &pick.repo);
        all.push(details);
    }
    refuse_failed_ci(adds)?;
    let mut groups: Vec<layout::PrAdd> = Vec::new();
    for (pick, details) in adds.iter().zip(&all) {
        let at = groups.iter().position(|g| g.project == pick.project);
        let at = match at {
            Some(at) => at,
            None => {
                let (name, root) = match &pick.project {
                    None => (f.project.clone(), root.clone()),
                    Some(p) => {
                        let spec = links.iter().find(|l| l.project == *p);
                        let spec = spec.ok_or_else(|| format!("project {p} isn't linked"))?;
                        (spec.name.clone(), spec.root.clone())
                    }
                };
                groups.push(layout::PrAdd {
                    project: pick.project.clone(),
                    name,
                    root,
                    picks: Vec::new(),
                });
                groups.len() - 1
            }
        };
        groups[at]
            .picks
            .push((pick.repo.clone(), details.pull.clone()));
    }
    Ok((layout::add_review(f, &groups)?, all))
}

/// `#12`, `#12 and #14`, `#12, #14 and #15`.
fn numbers_of(picks: &[Pick]) -> String {
    let all: Vec<String> = picks.iter().map(|p| format!("#{}", p.number)).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.join(""),
    }
}

/// Make the review of pull requests `picks` in project `project`, as
/// `feature_slug`, in `root` and the linked projects `links`: their
/// worktrees, its brief, and its record with the code's patch-id read. Off
/// the thread.
fn make_review(
    project: &str,
    root: &layout::Root,
    links: &[layout::LinkSpec],
    picks: &[Pick],
    title: &str,
    feature_slug: &str,
) -> Result<(Feature, Vec<PathBuf>), String> {
    let mut all = Vec::new();
    for pick in picks {
        let mut details = pr::read(&pick.main, &pick.host, &pick.slug, pick.number)?;
        if !details.is_open() {
            let state = details.state.to_ascii_lowercase();
            return Err(format!("#{} is {state}", pick.number));
        }
        details.pull.repo = feature::repo_key(pick.project.as_deref(), &pick.repo);
        all.push(details);
    }
    refuse_failed_ci(picks)?;
    let of = |project: Option<&str>| -> Vec<(String, pr::PullRef)> {
        (picks.iter().zip(&all))
            .filter(|(p, _)| p.project.as_deref() == project)
            .map(|(p, d)| (p.repo.clone(), d.pull.clone()))
            .collect()
    };
    let linked: Vec<layout::LinkedPicks> = (links.iter())
        .map(|spec| layout::LinkedPicks {
            spec: spec.clone(),
            picks: of(Some(&spec.project)),
        })
        .filter(|l| !l.picks.is_empty())
        .collect();
    // Its brief first: a folder made for nothing is easier to take back.
    let data = store::dir(None, project, feature_slug);
    let made_data = !data.exists();
    let brief = feature::artifacts::path(&data, feature::Stage::Discover)
        .unwrap_or_else(|| data.join("brief.md"));
    crate::projects::write_atomic(&brief, pr::briefs(&all).as_bytes())
        .map_err(|err| format!("couldn't write its brief {}: {err}", brief.display()))?;
    let (created, made) = match layout::create_review(root, &of(None), &linked, feature_slug) {
        Ok(created) => created,
        Err(err) => {
            if made_data && let Err(e) = std::fs::remove_dir_all(&data) {
                tracing::warn!("removing {}: {e}", data.display());
            }
            return Err(err);
        }
    };
    let mut ignores = created.ignores.clone();
    let now = feature::now();
    let mut feature = pr::record(project, root, created, &all, None, now);
    feature.slug = feature_slug.to_owned();
    if !title.trim().is_empty() {
        feature.title = title.trim().to_owned();
    }
    for (link, created) in made {
        ignores.extend(created.ignores);
        feature.links.push(link);
        feature.repos.extend(created.repos);
    }
    // Unread, the marks of its author's and CI's stages wait for the first
    // reading to bind them.
    match feature::patch::read(&feature) {
        Ok(reading) => {
            for (stage, mark) in feature.marks.range_mut(..pr::STAGES[0]) {
                if stage.bound() {
                    mark.patch = Some(reading.patch.clone());
                }
            }
        }
        Err(err) => tracing::warn!("reading the code of {feature_slug}: {err}"),
    }
    Ok((feature, ignores))
}

/// Refuse `picks` when the checks of one failed (`pr::ci_refusals`): its
/// CI is its Verify.
fn refuse_failed_ci(picks: &[Pick]) -> Result<(), String> {
    let reads: Vec<(PathBuf, String, u64)> = (picks.iter())
        .map(|p| (p.main.clone(), pr::repo_arg(&p.host, &p.slug), p.number))
        .collect();
    pr::ci_refusals(&reads).map_or(Ok(()), Err)
}

/// Review `feature`, just made, with its AI review's agent `reviewer` if
/// one was picked: set before anything can start that review.
fn reviewed_by(mut feature: Feature, reviewer: Option<String>) -> Feature {
    (feature.stage_agents).extend(reviewer.map(|name| (feature::Stage::AiReview, name)));
    feature
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reviewer_picked_in_the_dialog_starts_the_ai_review() {
        let made = reviewed_by(Feature::default(), Some("Cursor".into()));
        let picked = made.stage_agents.get(&feature::Stage::AiReview);
        assert_eq!(picked.map(String::as_str), Some("Cursor"));
        // The default needs no pick.
        let unpicked = reviewed_by(Feature::default(), None);
        assert!(unpicked.stage_agents.is_empty());
    }

    #[test]
    fn slugs_never_clash() {
        assert_eq!(free_slug("pr-12", &[]), "pr-12");
        let taken = vec!["pr-12".to_owned(), "pr-12-2".to_owned()];
        assert_eq!(free_slug("pr-12", &taken), "pr-12-3");
    }

    #[test]
    fn picks_say_what_to_add_and_what_to_take_out() {
        let pick = |project: Option<&str>, repo: &str, number| Pick {
            project: project.map(str::to_owned),
            repo: repo.into(),
            main: PathBuf::new(),
            host: "github.com".into(),
            slug: "o/r".into(),
            number,
            head_ref: "fix".into(),
        };
        let repo = |name: &str, project: Option<&str>| feature::Repo {
            name: name.into(),
            main: PathBuf::new(),
            base: String::new(),
            base_commit: String::new(),
            worktree: PathBuf::new(),
            touched: true,
            branch: None,
            project: project.map(str::to_owned),
        };
        let pull = |repo: &str, number| pr::PullRef {
            repo: repo.into(),
            number,
            ..Default::default()
        };
        let f = Feature {
            repos: vec![repo("api", None), repo("web", Some("shop"))],
            kind: feature::Kind::PrReview(vec![pull("api", 12), pull("shop:web", 12)]),
            ..Feature::default()
        };
        // web's #12 stays, api's goes, docs' #3 comes.
        let picks = [pick(Some("shop"), "web", 12), pick(None, "docs", 3)];
        let (adds, drops) = pull_changes(&f, &picks).unwrap();
        assert_eq!(adds, vec![picks[1].clone()]);
        assert_eq!(drops, vec!["api".to_owned()]);
        // Nothing new, nothing gone.
        let same = [pick(None, "api", 12), pick(Some("shop"), "web", 12)];
        assert_eq!(pull_changes(&f, &same), Ok((Vec::new(), Vec::new())));
        // Another of the same repository: one step at a time.
        let swap = [pick(None, "api", 14), pick(Some("shop"), "web", 12)];
        assert_eq!(
            pull_changes(&f, &swap),
            Err("api is on #12: leave it out first, then pick #14".into())
        );
    }

    #[test]
    fn several_are_named_together() {
        let pick = |number| Pick {
            project: None,
            repo: "api".into(),
            main: PathBuf::new(),
            host: "github.com".into(),
            slug: "o/api".into(),
            number,
            head_ref: "fix".into(),
        };
        assert_eq!(numbers_of(&[pick(12)]), "#12");
        assert_eq!(numbers_of(&[pick(12), pick(14)]), "#12 and #14");
        assert_eq!(numbers_of(&[pick(1), pick(2), pick(3)]), "#1, #2 and #3");
        assert_eq!(pr::slug_for(&[(12, "fix")]), "pr-12");
        assert_eq!(
            pr::slug_for(&[(12, "fix/Login"), (14, "fix/Login")]),
            "pr-fix-login"
        );
        assert_eq!(pr::slug_for(&[(12, "a"), (14, "b")]), "pr-12-14");
    }

    #[test]
    fn features_find_the_open_review_of_a_pull_request() {
        let mut features = crate::features::Features::default();
        assert_eq!(features.pr_review_of("p", "github.com", "o/r", 12), None);
        let pull = pr::PullRef {
            host: "github.com".into(),
            slug: "O/R".into(),
            number: 12,
            ..Default::default()
        };
        let review = Feature {
            slug: "review-12".into(),
            kind: feature::Kind::PrReview(vec![pull]),
            ..Feature::default()
        };
        features.all.insert("p".into(), vec![review]);
        let found = features.pr_review_of("p", "GitHub.com", "o/r", 12);
        assert_eq!(found.as_deref(), Some("review-12"));
        assert_eq!(features.pr_review_of("p", "github.com", "o/r", 13), None);
        assert_eq!(features.pr_review_of("q", "github.com", "o/r", 12), None);
        features.all.get_mut("p").unwrap()[0].status = Status::Done;
        assert_eq!(features.pr_review_of("p", "github.com", "o/r", 12), None);
    }
}
