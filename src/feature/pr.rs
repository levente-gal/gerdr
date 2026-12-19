//! A pull request on GitHub reviewed the way a feature is: a `Feature` of
//! `Kind::PrReview`, its worktree at the pull request's head
//! (`layout::create_pr`), in `<root>/.features/pr-<n>/`. It is born with
//! Discover, Plan, Plan review, Build and Verify marked by "pull request",
//! as its author did those and its CI verifies it, Build and Verify on the
//! code of its head; its review starts at AI review (`REVIEW_FROM`). Code
//! changed here goes through Verify here (`STAGES`, ADR 0031). Its brief is the pull
//! request's title and description (`brief`), so the stages that read one
//! (an agent's prompt, Manual test's criteria) read that.
//!
//! The pull request is the user's own when they wrote it on GitHub
//! (`PullRef::mine`); from a branch of this repository, gerdr then works on
//! that branch (`PullRef::own`). Someone else's, or one from a fork, gets a
//! branch of gerdr's that is never pushed.
//!
//! Reading one runs gh: call it off the UI thread (checklist D3).

use std::{collections::BTreeMap, path::Path, sync::Mutex};

use serde::{Deserialize, Serialize};

use crate::github::ci::CiState;

use super::{
    Event, Feature, Kind, Mark, Stage, VERSION,
    layout::{Created, Root},
};

/// The stages a pull request's review goes through, in order. Verify is
/// marked when it is made: the pull request's CI verifies its head, and one
/// whose required checks failed isn't reviewed (`ci_refusal`). Code changed
/// here comes back to it, its checks run here (`Feature::invalidate`).
pub const STAGES: [Stage; 5] = [
    Stage::Verify,
    Stage::AiReview,
    Stage::CodeReview,
    Stage::ManualTest,
    Stage::Ship,
];

/// Who marked the stages its author did.
pub const BY: &str = "pull request";

/// The stage its review starts at: those before are marked by `BY` when it
/// is made, and again when GitHub moves its head (`Feature::head_moved`).
pub const REVIEW_FROM: Stage = Stage::AiReview;

/// What `gh pr view` is asked for.
const FIELDS: &str = "number,title,body,author,baseRefName,headRefName,headRefOid,\
                      isCrossRepository,url,state,isDraft";

/// A pull request a review is of, as it was last read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRef {
    /// The repository of the review it is of, by `Repo::key`; empty in a
    /// record of one pull request, from before reviews held several: its
    /// first repository's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    /// `github.com`, or a GitHub Enterprise host.
    pub host: String,
    /// `owner/repo`.
    pub slug: String,
    pub number: u64,
    /// Its title, as read when the review took it; empty in a record from
    /// before that was kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Its page.
    pub url: String,
    /// Its author's login.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// The user wrote it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mine: bool,
    /// The branch it goes into: `main`.
    pub base_ref: String,
    /// Its branch, in the repository it comes from.
    pub head_ref: String,
    /// The commit its head was at when the worktree was last moved to it.
    pub head_sha: String,
    /// It comes from a fork.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cross_repo: bool,
    /// How GitHub had it when last read (see `pr_watch`), kept from when
    /// that last changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<Remote>,
    /// Someone else's, fixed here: what its review wants goes to an agent
    /// here, and its fixes are pushed to its branch from Ship's page, as
    /// for the user's own (`works_here`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fix_here: bool,
    /// The repository its branch is in, `owner/repo`, when that isn't
    /// `slug` (a fork's), as read when fixing it here was asked for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub head_repo: String,
}

/// A pull request as GitHub had it when last read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    /// Unix seconds it was first read so.
    pub at: u64,
    pub head_sha: String,
    pub base_ref: String,
    /// `OPEN`, `CLOSED`, `MERGED`.
    pub state: String,
    /// Its checks on `head_sha`, each once (`ci::rollup_checks`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CiCheck>,
}

/// One check GitHub ran on a pull request's head: a check run of GitHub
/// Actions or of an app, or a commit status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiCheck {
    pub name: String,
    pub state: CiState,
    /// Its page, if GitHub gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// What reading a pull request again changed of what was kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Nothing,
    /// Only how its checks stand.
    Checks,
    /// Its head, base or state.
    Pull,
}

/// How a pull request's checks on the head reviewed stand, all told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// None ran, or none was reported.
    None,
    /// Some haven't finished.
    Running,
    /// All finished, some not passed.
    Failed,
    Passed,
}

/// The checks `checks` counted: how many there are, passed and failed (or
/// of an unknown end), the rest still running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ci {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub running: usize,
}

impl Ci {
    pub fn of(checks: &[CiCheck]) -> Self {
        let count =
            |want: &dyn Fn(CiState) -> bool| checks.iter().filter(|c| want(c.state)).count();
        Self {
            total: checks.len(),
            passed: count(&|s| s == CiState::Passed),
            failed: count(&|s| matches!(s, CiState::Failed | CiState::Unknown)),
            running: count(&|s| s == CiState::Running),
        }
    }

    pub fn verdict(&self) -> Verdict {
        match () {
            _ if self.total == 0 => Verdict::None,
            _ if self.running > 0 => Verdict::Running,
            _ if self.failed > 0 => Verdict::Failed,
            _ => Verdict::Passed,
        }
    }
}

/// The GitHub Actions runs of `checks` that didn't pass, by id, from their
/// pages (`…/actions/runs/<id>/job/…`): those `gh run rerun --failed` takes.
/// Other checks (an app's, a status) can't be run again from here.
pub fn rerun_ids(checks: &[CiCheck]) -> Vec<u64> {
    let mut ids: Vec<u64> = (checks.iter())
        .filter(|c| matches!(c.state, CiState::Failed | CiState::Unknown))
        .filter_map(|c| run_id(c.link.as_deref()?))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The id of the GitHub Actions run whose page `link` is, if it is one's
/// (`…/actions/runs/<id>/job/…`).
pub fn run_id(link: &str) -> Option<u64> {
    let (_, after) = link.split_once("/actions/runs/")?;
    after.split(['/', '?', '#']).next()?.parse().ok()
}

impl Remote {
    /// Whether `other` says the same of it, whenever read, but for its
    /// checks.
    pub fn same(&self, other: &Remote) -> bool {
        self.head_sha == other.head_sha
            && self.base_ref == other.base_ref
            && self.state.eq_ignore_ascii_case(&other.state)
    }

    pub fn is_open(&self) -> bool {
        self.state.eq_ignore_ascii_case("open")
    }

    pub fn merged(&self) -> bool {
        self.state.eq_ignore_ascii_case("merged")
    }
}

impl PullRef {
    /// The user's own, from a branch of this repository: gerdr works on
    /// that branch, and its fixes can be pushed to it.
    pub fn own(&self) -> bool {
        self.mine && !self.cross_repo
    }

    /// Its review's fixes are made here and pushed to its branch: the
    /// user's own, or someone else's they chose to fix (`fix_here`).
    pub fn works_here(&self) -> bool {
        self.own() || self.fix_here
    }

    /// Where its fixes are pushed: `origin` for a branch of this repository,
    /// else its fork's address, made from origin's (`origin`).
    pub fn push_remote(&self, origin: &str) -> Option<String> {
        match self.cross_repo && !self.head_repo.is_empty() {
            false => Some("origin".to_owned()),
            true => fork_url(origin, &self.slug, &self.head_repo),
        }
    }

    /// The slug of its review: `pr-12`.
    pub fn feature_slug(&self) -> String {
        slug_of(self.number)
    }

    /// The branch its worktree is on: its own for the user's own, else
    /// `gerdr/pr-<n>`.
    pub fn branch(&self) -> String {
        match self.own() {
            true => self.head_ref.clone(),
            false => format!("gerdr/pr-{}", self.number),
        }
    }

    /// Where its head is fetched to: `refs/gerdr/pr/<n>`.
    pub fn fetch_ref(&self) -> String {
        format!("refs/gerdr/pr/{}", self.number)
    }

    /// What has its head as GitHub has it: origin's branch for the user's
    /// own, else `fetch_ref`. Commits not in it are only here.
    pub fn pushed_ref(&self) -> String {
        match self.own() {
            true => format!("origin/{}", self.head_ref),
            false => self.fetch_ref(),
        }
    }

    /// How `gh --repo` names its repository.
    pub fn repo_arg(&self) -> String {
        repo_arg(&self.host, &self.slug)
    }

    /// GitHub has another head or base for it than its worktree is on,
    /// while it is open: what it has.
    pub fn moved(&self) -> Option<&Remote> {
        (self.remote.as_ref())
            .filter(|r| r.is_open() && (r.head_sha != self.head_sha || r.base_ref != self.base_ref))
    }

    /// It was merged or closed on GitHub: how it ended.
    pub fn ended(&self) -> Option<&Remote> {
        (self.remote.as_ref()).filter(|r| !r.is_open())
    }

    /// Keep `read`, what GitHub has of it now, but what it says the same of
    /// (when that first was so stays): what changed.
    pub fn take_remote(&mut self, read: Remote) -> Change {
        match &mut self.remote {
            Some(kept) if kept.same(&read) => match kept.checks == read.checks {
                true => Change::Nothing,
                false => {
                    kept.checks = read.checks;
                    Change::Checks
                }
            },
            _ => {
                self.remote = Some(read);
                Change::Pull
            }
        }
    }

    /// GitHub's checks of the head its worktree is on, once read: none
    /// known of another head.
    pub fn checks(&self) -> Option<&[CiCheck]> {
        (self.remote.as_ref())
            .filter(|r| r.head_sha == self.head_sha)
            .map(|r| r.checks.as_slice())
    }

    /// How those checks stand, all told.
    pub fn ci(&self) -> Option<Ci> {
        self.checks().map(Ci::of)
    }

    /// Its checks' page.
    pub fn checks_url(&self) -> String {
        format!("{}/checks", self.url.trim_end_matches('/'))
    }

    /// It is on the head and base `remote` has now.
    pub fn moved_to(&mut self, head_sha: &str, base_ref: &str) {
        self.head_sha = head_sha.to_owned();
        self.base_ref = base_ref.to_owned();
    }

    /// Its head, short: `abc1234`.
    pub fn short_head(&self) -> &str {
        self.head_sha.get(..7).unwrap_or(&self.head_sha)
    }
}

impl Feature {
    /// What its reviews want goes to GitHub, as comments of the review the
    /// user submits: a review of someone else's pull request (or of one of
    /// the user's own from a fork). The user's own gets fixed by an agent.
    // shortcut: one say for the whole review; with the user's own and
    // someone else's in one, all comment (nothing is fixed here that can't
    // be pushed). Per repository once mixed reviews matter.
    pub fn posts_review(&self) -> bool {
        self.pulls().iter().any(|p| !p.works_here())
    }

    /// Whether `stage` of a pull request's review is its author's and its
    /// CI's: marked when the review was made, never done here. Verify is
    /// done here too where fixes are made here (ADR 0031).
    pub fn authors(&self, stage: Stage) -> bool {
        self.pull().is_some()
            && stage < REVIEW_FROM
            && (stage != Stage::Verify || self.posts_review())
    }

    /// Whether its Verify mark is its pull request's CI's, not checks run
    /// here: as the review was made, or since GitHub moved its head.
    pub fn verified_by_ci(&self) -> bool {
        self.pull().is_some() && (self.marks.get(&Stage::Verify)).is_some_and(|m| m.by == BY)
    }

    /// GitHub moved its head, and its worktree to it: its author built that
    /// code and its CI verifies it, so the stages before `REVIEW_FROM` are
    /// marked by `BY` again, for the next reading to bind (`invalidate`),
    /// and the stages from it are to do again on the new code.
    pub fn head_moved(&mut self, now: u64) {
        for stage in (Stage::ALL.into_iter()).filter(|s| s.bound() && *s < REVIEW_FROM) {
            let mark = Mark {
                at: now,
                by: BY.to_owned(),
                note: String::new(),
                patch: None,
            };
            self.marks.insert(stage, mark);
        }
        self.untick(REVIEW_FROM, now);
    }

    /// Whether a fresh AI review agent is to start on its new head: AI
    /// review is its stage and no reviewer is at work. One at its gate, or
    /// gone, reviewed older code: its chat is not the way to review again.
    pub fn reviews_new_head(&self) -> bool {
        self.status == super::Status::Open
            && self.current() == Some(REVIEW_FROM)
            && (self.runs.get(&REVIEW_FROM)).is_none_or(|r| r.ready().is_some() || !r.live())
    }

    /// Its pull requests worked on here whose repository's head, as
    /// `reading` found it, isn't theirs on GitHub: commits to push. All
    /// worked on here while its code wasn't read.
    pub fn unpushed(&self, reading: Option<&super::patch::Reading>) -> Vec<&PullRef> {
        (self.pulls().iter())
            .filter(|p| p.works_here())
            .filter(|p| {
                let repo = self.repo(&p.repo).or(self.repos.first());
                let head = (reading.zip(repo)).and_then(|(r, repo)| r.heads.get(&repo.key()));
                head != Some(&p.head_sha)
            })
            .collect()
    }

    /// Fix here… was switched on: findings wanted hold AI review up again
    /// (as comments for GitHub they didn't), so done, it opens again for
    /// them to be sent. Whether it did.
    pub fn findings_wait_again(&mut self, now: u64) -> bool {
        self.review.as_ref().is_some_and(|r| r.open() > 0)
            && self.is_done(Stage::AiReview)
            && self.untick(Stage::AiReview, now)
    }
}

impl Feature {
    /// A pull request of it GitHub has another head or base of than its
    /// worktree is on, while open: the first, and what GitHub has.
    pub fn pr_moved(&self) -> Option<(&PullRef, &Remote)> {
        self.pulls().iter().find_map(|p| Some((p, p.moved()?)))
    }

    /// The title a review of its pull requests gets by itself (`title_of`):
    /// `#12 Fix the login +1`; `None` when the first one's title wasn't kept.
    pub fn auto_title(&self) -> Option<String> {
        let [first, rest @ ..] = self.pulls() else {
            return None;
        };
        if first.title.is_empty() {
            return None;
        }
        let one = format!("#{} {}", first.number, first.title);
        Some(match rest.len() {
            0 => one,
            n => format!("{one} +{n}"),
        })
    }

    /// How its pull requests ended, once all of them did: the last to.
    pub fn pr_ended(&self) -> Option<&Remote> {
        let ended: Option<Vec<&Remote>> = self.pulls().iter().map(PullRef::ended).collect();
        ended
            .filter(|all| !all.is_empty())?
            .into_iter()
            .max_by_key(|r| r.at)
    }

    /// GitHub's checks of the heads reviewed, all its pull requests' told
    /// together: none until each is read.
    pub fn pr_ci(&self) -> Option<Ci> {
        let mut all = Ci::default();
        for pull in self.pulls() {
            let ci = pull.ci()?;
            all.total += ci.total;
            all.passed += ci.passed;
            all.failed += ci.failed;
            all.running += ci.running;
        }
        (!self.pulls().is_empty()).then_some(all)
    }

    /// Its pull requests' checks, each with the pull request it is of.
    pub fn pr_checks(&self) -> Vec<(&PullRef, &CiCheck)> {
        (self.pulls().iter())
            .flat_map(|p| p.checks().unwrap_or_default().iter().map(move |c| (p, c)))
            .collect()
    }
}

/// A review's pull requests as a record has them: a list, or one alone, as
/// a record from before reviews held several kept it.
pub fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<PullRef>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Kept {
        Many(Vec<PullRef>),
        One(Box<PullRef>),
    }
    Ok(match Kept::deserialize(d)? {
        Kept::Many(all) => all,
        Kept::One(one) => vec![*one],
    })
}

/// The address of fork `head_repo` (`owner/repo`) of repository `slug`,
/// as origin's address `origin` names `slug`: `git@github.com:o/r.git`
/// gives `git@github.com:f/r.git`, an https one likewise.
pub fn fork_url(origin: &str, slug: &str, head_repo: &str) -> Option<String> {
    let origin = origin.trim();
    let at = origin
        .to_ascii_lowercase()
        .rfind(&slug.to_ascii_lowercase())?;
    let tail = &origin[at + slug.len()..];
    if !(tail.is_empty() || tail == ".git" || tail == "/") {
        return None;
    }
    Some(format!("{}{head_repo}{tail}", &origin[..at]))
}

/// What `gh pr view --json PUSH_FIELDS` prints.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushView {
    #[serde(default)]
    maintainer_can_modify: bool,
    #[serde(default)]
    is_cross_repository: bool,
    #[serde(default)]
    head_repository: Option<Named>,
    #[serde(default)]
    head_repository_owner: Option<Login>,
}

#[derive(Debug, Default, Deserialize)]
struct Named {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Permission {
    #[serde(default)]
    viewer_permission: String,
}

/// Whether the user can push to a pull request's branch: its repository,
/// or why not; or why GitHub couldn't be asked.
pub type Access = Result<Result<String, String>, String>;

/// Whether the user can push to `pull`'s branch, read with gh in `dir`: its
/// head repository (`owner/repo`), or why not.
pub fn push_access(dir: &Path, pull: &PullRef) -> Access {
    let n = pull.number.to_string();
    let arg = pull.repo_arg();
    let fields = "maintainerCanModify,isCrossRepository,headRepository,headRepositoryOwner";
    let view: PushView =
        crate::github::ci::gh_json(dir, &["pr", "view", &n, "--repo", &arg, "--json", fields])?;
    let owner = view
        .head_repository_owner
        .map(|o| o.login)
        .unwrap_or_default();
    let name = view.head_repository.map(|r| r.name).unwrap_or_default();
    if view.is_cross_repository {
        let me = viewer(dir, &pull.host).unwrap_or_default();
        let theirs = format!("{owner}/{name}");
        if owner.is_empty() || name.is_empty() {
            return Ok(Err(format!(
                "GitHub didn't say where #{}'s branch is",
                pull.number
            )));
        }
        return Ok(
            match view.maintainer_can_modify || owner.eq_ignore_ascii_case(&me) {
                true => Ok(theirs),
                false => Err(format!(
                    "#{} comes from {theirs}, whose author doesn't let maintainers push to it",
                    pull.number
                )),
            },
        );
    }
    let perm: Permission =
        crate::github::ci::gh_json(dir, &["repo", "view", &arg, "--json", "viewerPermission"])?;
    Ok(match perm.viewer_permission.as_str() {
        "ADMIN" | "MAINTAIN" | "WRITE" => Ok(pull.slug.clone()),
        _ => Err(format!("You can't push to {}", pull.slug)),
    })
}

/// The slug of pull request `number`'s review: `pr-12`.
pub fn slug_of(number: u64) -> String {
    format!("pr-{number}")
}

/// How `gh --repo` names repository `slug` of `host`: `owner/repo` on
/// github.com, `host/owner/repo` elsewhere.
pub fn repo_arg(host: &str, slug: &str) -> String {
    match host {
        "github.com" => slug.to_owned(),
        _ => format!("{host}/{slug}"),
    }
}

/// A pull request as `read` found it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub pull: PullRef,
    pub title: String,
    pub body: String,
    /// `OPEN`, `CLOSED`, `MERGED`.
    pub state: String,
    pub draft: bool,
}

impl Details {
    pub fn is_open(&self) -> bool {
        self.state.eq_ignore_ascii_case("open")
    }
}

/// What `gh pr view --json FIELDS` prints.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    number: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    author: Option<Login>,
    base_ref_name: String,
    head_ref_name: String,
    head_ref_oid: String,
    #[serde(default)]
    is_cross_repository: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    is_draft: bool,
}

#[derive(Debug, Default, Deserialize)]
struct Login {
    #[serde(default)]
    login: String,
}

/// `view` of repository `slug` of `host`, written by the user when they are
/// `me`.
fn details_of(view: View, host: &str, slug: &str, me: &str) -> Details {
    let author = view.author.map(|a| a.login).unwrap_or_default();
    let mine = !me.is_empty() && author.eq_ignore_ascii_case(me);
    let url = match view.url.is_empty() {
        true => format!("https://{host}/{slug}/pull/{}", view.number),
        false => view.url,
    };
    Details {
        pull: PullRef {
            repo: String::new(),
            host: host.to_owned(),
            slug: slug.to_owned(),
            number: view.number,
            title: view.title.trim().to_owned(),
            url,
            author,
            mine,
            base_ref: view.base_ref_name,
            head_ref: view.head_ref_name,
            head_sha: view.head_ref_oid,
            cross_repo: view.is_cross_repository,
            remote: None,
            fix_here: false,
            head_repo: String::new(),
        },
        title: view.title,
        body: view.body,
        state: view.state,
        draft: view.is_draft,
    }
}

/// Read pull request `number` of repository `slug` of `host` with gh, run
/// in `dir`. Whether it is the user's own comes from who gh is signed in
/// as; when that can't be read, it is taken as someone else's, and logged.
pub fn read(dir: &Path, host: &str, slug: &str, number: u64) -> Result<Details, String> {
    let n = number.to_string();
    let arg = repo_arg(host, slug);
    let view: View =
        crate::github::ci::gh_json(dir, &["pr", "view", &n, "--repo", &arg, "--json", FIELDS])?;
    if view.head_ref_oid.is_empty() || view.base_ref_name.is_empty() {
        return Err(format!("gh gave no head or base of #{number}"));
    }
    let me = viewer(dir, host).unwrap_or_else(|err| {
        tracing::warn!("couldn't tell who is signed in to {host}: {err}");
        String::new()
    });
    Ok(details_of(view, host, slug, &me))
}

/// What `gh pr view --json REMOTE_FIELDS` prints.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteView {
    head_ref_oid: String,
    base_ref_name: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    status_check_rollup: serde_json::Value,
}

/// How GitHub has `pull` now, read with gh in `dir` at `now`.
pub fn read_remote(dir: &Path, pull: &PullRef, now: u64) -> Result<Remote, String> {
    let n = pull.number.to_string();
    let arg = pull.repo_arg();
    let fields = "headRefOid,baseRefName,state,statusCheckRollup";
    let view: RemoteView =
        crate::github::ci::gh_json(dir, &["pr", "view", &n, "--repo", &arg, "--json", fields])?;
    if view.head_ref_oid.is_empty() {
        return Err(format!("gh gave no head of #{}", pull.number));
    }
    Ok(Remote {
        at: now,
        head_sha: view.head_ref_oid,
        base_ref: view.base_ref_name,
        state: view.state,
        checks: (crate::github::ci::rollup_checks(view.status_check_rollup).into_iter())
            .map(|c| CiCheck {
                name: c.name,
                state: c.state,
                link: c.link,
            })
            .collect(),
    })
}

/// The logins gh is signed in as, by host, once read.
static VIEWERS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// Who gh is signed in to `host` as, read the first time.
fn viewer(dir: &Path, host: &str) -> Result<String, String> {
    if let Some(login) = VIEWERS.lock().ok().and_then(|v| v.get(host).cloned()) {
        return Ok(login);
    }
    let user: Login = crate::github::ci::gh_json(dir, &["api", "--hostname", host, "user"])?;
    if user.login.is_empty() {
        return Err("gh gave no login".into());
    }
    if let Ok(mut known) = VIEWERS.lock() {
        known.insert(host.to_owned(), user.login.clone());
    }
    Ok(user.login)
}

/// The brief of its review: the pull request's title and description.
pub fn brief(details: &Details) -> String {
    let pull = &details.pull;
    let by = match pull.author.is_empty() {
        true => String::new(),
        false => format!(" by @{}", pull.author),
    };
    let body = details.body.trim();
    let body = match body.is_empty() {
        true => "_No description._",
        false => body,
    };
    format!(
        "# {}\n\nPull request [#{}]({}){by}: `{}` into `{}`.\n\n{body}\n",
        details.title.trim(),
        pull.number,
        pull.url,
        pull.head_ref,
        pull.base_ref,
    )
}

/// The title of its review: `#12 Fix the login`.
pub fn title(details: &Details) -> String {
    format!("#{} {}", details.pull.number, details.title.trim())
}

/// `text`, a review's brief (see `briefs`), without the section of the
/// pull request whose page is `url`; `None` when it has none. A section
/// runs from its `# ` title, followed by its `Pull request [#` line, to
/// the next one's.
pub fn brief_without(text: &str, url: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let opens = |i: usize| {
        lines[i].starts_with("# ")
            && (lines[i + 1..].iter())
                .find(|l| !l.trim().is_empty())
                .is_some_and(|l| l.starts_with("Pull request [#"))
    };
    let starts: Vec<usize> = (0..lines.len()).filter(|&i| opens(i)).collect();
    let link = format!("]({url})");
    let at = starts.iter().position(|&s| {
        (lines[s..].iter())
            .find(|l| l.starts_with("Pull request [#"))
            .is_some_and(|l| l.contains(&link))
    })?;
    let end = starts.get(at + 1).copied().unwrap_or(lines.len());
    let kept: Vec<&str> = (lines[..starts[at]].iter())
        .chain(&lines[end..])
        .copied()
        .collect();
    Some(format!("{}\n", kept.join("\n").trim_end()))
}

/// The brief of a review of several: each one's, in turn.
pub fn briefs(all: &[Details]) -> String {
    all.iter().map(brief).collect::<Vec<_>>().join("\n")
}

/// The title of a review of several: the first one's, `+N` for the rest.
pub fn title_of(all: &[Details]) -> String {
    match all {
        [] => String::new(),
        [one] => title(one),
        [first, rest @ ..] => format!("{} +{}", title(first), rest.len()),
    }
}

/// The slug of a review of pull requests `all` (numbers and head
/// branches): `pr-12`, `pr-<branch>` when all are on one branch name, else
/// `pr-12-14`.
pub fn slug_for(all: &[(u64, &str)]) -> String {
    let [(first, branch), rest @ ..] = all else {
        return "pr".into();
    };
    if rest.is_empty() {
        return slug_of(*first);
    }
    if rest.iter().all(|(_, b)| b == branch) && !branch.is_empty() {
        return format!("pr-{}", crate::projects::slugify(branch, &[]));
    }
    let numbers: Vec<String> = all.iter().map(|(n, _)| n.to_string()).collect();
    format!("pr-{}", numbers.join("-"))
}

/// An open pull request of a repository, as `open_pulls` lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OpenPull {
    pub number: u64,
    pub title: String,
    pub head_ref: String,
    pub author: String,
    pub draft: bool,
    pub url: String,
    /// The user wrote it.
    pub mine: bool,
    /// How its checks stand, the required ones when its repository
    /// requires some (see `required_ci`).
    pub ci: CiState,
    /// Its checks that failed, by name: its review is refused (`ci_refusal`).
    pub failed: Vec<String>,
}

/// What `gh pr list --json LIST_FIELDS` prints of one.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListView {
    number: u64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    author: Option<Login>,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    status_check_rollup: serde_json::Value,
}

/// What `gh pr checks --json name,bucket` prints of one check.
#[derive(Debug, Deserialize)]
struct CheckView {
    name: String,
    /// `pass`, `fail`, `pending`, `skipping` or `cancel`.
    bucket: String,
}

/// How the checks of pull request `number` of `arg` (`repo_arg`) stand,
/// read with gh in `dir`: the ones its repository requires, or all of them
/// when it requires none; with the names of those that failed or were
/// cancelled. A pull request whose checks failed isn't reviewed here: its
/// CI is its Verify (`ci_refusal`).
pub fn required_ci(dir: &Path, arg: &str, number: u64) -> Result<(CiState, Vec<String>), String> {
    let n = number.to_string();
    let required = [
        "pr",
        "checks",
        &n,
        "--repo",
        arg,
        "--required",
        "--json",
        "name,bucket",
    ];
    let none = |err: &str| err.starts_with("no checks") || err.starts_with("no required checks");
    let checks: Vec<CheckView> = match crate::github::ci::gh_json(dir, &required) {
        Err(err) if err.starts_with("no required checks") => {
            let all = ["pr", "checks", &n, "--repo", arg, "--json", "name,bucket"];
            match crate::github::ci::gh_json(dir, &all) {
                Err(err) if none(&err) => Vec::new(),
                read => read?,
            }
        }
        Err(err) if none(&err) => Vec::new(),
        read => read?,
    };
    Ok(ci_of(checks))
}

/// How `checks` stand, all told, and the names of those that failed or
/// were cancelled.
fn ci_of(checks: Vec<CheckView>) -> (CiState, Vec<String>) {
    let any = |bucket: &str| checks.iter().any(|c| c.bucket == bucket);
    let state = match () {
        _ if any("fail") || any("cancel") => CiState::Failed,
        _ if any("pending") => CiState::Running,
        _ if any("pass") || any("skipping") => CiState::Passed,
        _ => CiState::Unknown,
    };
    let failed = (checks.into_iter())
        .filter(|c| matches!(c.bucket.as_str(), "fail" | "cancel"))
        .map(|c| c.name)
        .collect();
    (state, failed)
}

/// What failed of pull request `number`'s checks, `failed` by name:
/// "#12's checks failed (build, lint and 2 more)". None when none did.
pub fn ci_failed(number: u64, failed: &[String]) -> Option<String> {
    const SHOWN: usize = 3;
    let (first, rest) = failed.split_at(failed.len().min(SHOWN));
    let names = match rest.len() {
        0 => first.join(", "),
        n => format!("{} and {n} more", first.join(", ")),
    };
    (!failed.is_empty()).then(|| format!("#{number}'s checks failed ({names})"))
}

/// Why pull request `number`, its checks `failed` failed, isn't reviewed
/// here: its CI is its Verify. None when none failed.
pub fn ci_refusal(number: u64, failed: &[String]) -> Option<String> {
    ci_failed(number, failed).map(|what| format!("{what}: review it once its CI passes"))
}

/// Why pull requests `pulls` aren't reviewed, their checks read now side
/// by side (`required_ci`): each with a folder of its repository, its
/// `repo_arg` and number. None when none failed; one gh can't read is let
/// through, logged.
pub fn ci_refusals(pulls: &[(std::path::PathBuf, String, u64)]) -> Option<String> {
    let read = |(dir, arg, number): &(std::path::PathBuf, String, u64)| match required_ci(
        dir, arg, *number,
    ) {
        Ok((_, failed)) => ci_refusal(*number, &failed),
        Err(err) => {
            tracing::warn!("reading the checks of #{number} of {arg}: {err}");
            None
        }
    };
    let refusals: Vec<String> = std::thread::scope(|scope| {
        let reads: Vec<_> = pulls.iter().map(|p| scope.spawn(move || read(p))).collect();
        reads
            .into_iter()
            .filter_map(|r| r.join().ok().flatten())
            .collect()
    });
    (!refusals.is_empty()).then(|| refusals.join("; "))
}

/// The pull requests of `feature` as `ci_refusals` reads them.
pub fn ci_reads(feature: &Feature) -> Vec<(std::path::PathBuf, String, u64)> {
    (feature.pulls().iter())
        .filter_map(|p| {
            let repo = feature.repo(&p.repo).or(feature.repos.first())?;
            Some((repo.main.clone(), p.repo_arg(), p.number))
        })
        .collect()
}

/// Read the required checks of those of `pulls` of `arg` whose checks
/// rolled up as failed, side by side, with gh in `main`: a failed check
/// its repository doesn't require doesn't fail it. One gh can't read is
/// of an unknown CI.
fn settle_ci(main: &Path, arg: &str, pulls: &mut [OpenPull]) {
    std::thread::scope(|scope| {
        let reads: Vec<_> = (pulls.iter())
            .enumerate()
            .filter(|(_, p)| p.ci == CiState::Failed)
            .map(|(i, p)| {
                let number = p.number;
                (i, scope.spawn(move || required_ci(main, arg, number)))
            })
            .collect();
        for (i, read) in reads {
            let read = read
                .join()
                .unwrap_or_else(|_| Err("its read panicked".into()));
            let pull = &mut pulls[i];
            match read {
                Ok((ci, failed)) => (pull.ci, pull.failed) = (ci, failed),
                Err(err) => {
                    tracing::warn!("reading the checks of #{} of {arg}: {err}", pull.number);
                    pull.ci = CiState::Unknown;
                }
            }
        }
    });
}

/// Why a repository's open pull requests aren't read (`open_pulls`).
pub const NOT_ON_GITHUB: &str = "its origin isn't on GitHub";

/// The open pull requests of the repository whose main worktree is `main`,
/// the user's own first, then the newest; at most 100. Pull request
/// `wanted` (host, slug, number) of this repository comes last when the
/// list lacks it: closed, or past the 100.
pub fn open_pulls(
    main: &Path,
    wanted: Option<&(String, String, u64)>,
) -> Result<Vec<OpenPull>, String> {
    let (host, slug) = (crate::git::web_url(main).as_deref())
        .and_then(crate::github::ci::github_repository)
        .ok_or_else(|| NOT_ON_GITHUB.to_owned())?;
    let arg = repo_arg(&host, &slug);
    let fields = "number,title,headRefName,author,isDraft,url,statusCheckRollup";
    let args = [
        "pr", "list", "--repo", &arg, "--state", "open", "-L", "100", "--json", fields,
    ];
    let listed: Vec<ListView> = crate::github::ci::gh_json(main, &args)?;
    let me = viewer(main, &host).unwrap_or_else(|err| {
        tracing::warn!("couldn't tell who is signed in to {host}: {err}");
        String::new()
    });
    let mut pulls = listed_pulls(listed, &me);
    if let Some(number) = unlisted_wanted(&pulls, wanted, &host, &slug) {
        match read(main, &host, &slug, number) {
            Ok(details) => pulls.push(listed_from(details)),
            Err(err) => tracing::warn!("reading #{number} of {slug}: {err}"),
        }
    }
    settle_ci(main, &arg, &mut pulls);
    Ok(pulls)
}

/// The number of `wanted` when it is of repository `slug` of `host` and
/// `pulls` lacks it.
fn unlisted_wanted(
    pulls: &[OpenPull],
    wanted: Option<&(String, String, u64)>,
    host: &str,
    slug: &str,
) -> Option<u64> {
    let (h, s, number) = wanted?;
    let ours = h.eq_ignore_ascii_case(host) && s.eq_ignore_ascii_case(slug);
    (ours && !pulls.iter().any(|p| p.number == *number)).then_some(*number)
}

/// A pull request `read` found as a listed one; one not open says so in
/// its title.
fn listed_from(d: Details) -> OpenPull {
    OpenPull {
        number: d.pull.number,
        title: match d.is_open() {
            true => d.pull.title,
            false => format!("{} ({})", d.pull.title, d.state.to_lowercase()),
        },
        head_ref: d.pull.head_ref,
        author: d.pull.author,
        draft: d.draft,
        url: d.pull.url,
        mine: d.pull.mine,
        ..OpenPull::default()
    }
}

/// `listed`, the user being `me`, in `open_pulls`' order.
fn listed_pulls(listed: Vec<ListView>, me: &str) -> Vec<OpenPull> {
    let mut all: Vec<OpenPull> = (listed.into_iter())
        .map(|v| {
            let author = v.author.map(|a| a.login).unwrap_or_default();
            OpenPull {
                mine: !me.is_empty() && author.eq_ignore_ascii_case(me),
                number: v.number,
                title: v.title.trim().to_owned(),
                head_ref: v.head_ref_name,
                author,
                draft: v.is_draft,
                url: v.url,
                ci: crate::github::ci::row_state(&crate::github::ci::rollup_checks(
                    v.status_check_rollup,
                )),
                failed: Vec::new(),
            }
        })
        .collect();
    all.sort_by_key(|p| (!p.mine, std::cmp::Reverse(p.number)));
    all
}

/// The record of the review of `details` in project `project`, its folder
/// `created` in `root`, made at `now`. The stages before `REVIEW_FROM` are
/// marked done by `BY`, the bound ones on `patch`: the code's patch-id
/// once read (none leaves their marks for the first reading to bind, see
/// `Feature::invalidate`).
pub fn record(
    project: &str,
    root: &Root,
    created: Created,
    all: &[Details],
    patch: Option<&str>,
    now: u64,
) -> Feature {
    let marks = (Stage::ALL.into_iter())
        .filter(|s| *s < REVIEW_FROM)
        .map(|stage| {
            let mark = Mark {
                at: now,
                by: BY.to_owned(),
                note: String::new(),
                patch: patch.filter(|_| stage.bound()).map(str::to_owned),
            };
            (stage, mark)
        })
        .collect();
    // One alone is its folder's first repository's, unless it says.
    let pulls: Vec<PullRef> = (all.iter().zip(0..))
        .map(|(d, i)| {
            let mut pull = d.pull.clone();
            if pull.repo.is_empty() {
                pull.repo = (created.repos.get(i))
                    .map(super::Repo::key)
                    .unwrap_or_default();
            }
            pull
        })
        .collect();
    let started: Vec<String> = (pulls.iter())
        .map(|p| format!("#{} at {}", p.number, p.short_head()))
        .collect();
    Feature {
        version: VERSION,
        kind: Kind::PrReview(pulls),
        slug: slug_for(
            &(all.iter())
                .map(|d| (d.pull.number, d.pull.head_ref.as_str()))
                .collect::<Vec<_>>(),
        ),
        title: title_of(all),
        project: project.to_owned(),
        created: now,
        root: root.path.clone(),
        dir: created.dir,
        multi: root.multi,
        repos: created.repos,
        marks,
        history: vec![Event {
            at: now,
            what: format!("review of {} started", started.join(", ")),
        }],
        ..Feature::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against GitHub itself, by gh: `GERDR_CI_PROBE="dir repo n want"`
    /// lines, `;` apart, want one of failed/passed/running/unknown.
    #[test]
    #[ignore = "reads GitHub"]
    fn required_ci_reads_githubs_checks() {
        let probe = std::env::var("GERDR_CI_PROBE").unwrap_or_default();
        for line in probe.split(';').filter(|l| !l.trim().is_empty()) {
            let [dir, repo, n, want] = line.split_whitespace().collect::<Vec<_>>()[..] else {
                panic!("bad probe line {line}")
            };
            let (state, failed) = required_ci(Path::new(dir), repo, n.parse().unwrap()).unwrap();
            println!(
                "{repo}#{n}: {state:?} {failed:?} {:?}",
                ci_refusal(n.parse().unwrap(), &failed)
            );
            assert_eq!(format!("{state:?}").to_lowercase(), want, "{repo}#{n}");
        }
    }

    #[test]
    fn checks_fail_on_a_failed_or_cancelled_one_and_say_which() {
        let check = |name: &str, bucket: &str| CheckView {
            name: name.into(),
            bucket: bucket.into(),
        };
        let ci = |checks: Vec<CheckView>| ci_of(checks);
        assert_eq!(ci(vec![]), (CiState::Unknown, vec![]));
        assert_eq!(
            ci(vec![check("a", "pass"), check("b", "skipping")]),
            (CiState::Passed, vec![])
        );
        assert_eq!(
            ci(vec![check("a", "pass"), check("b", "pending")]),
            (CiState::Running, vec![])
        );
        let (state, failed) = ci(vec![
            check("a", "fail"),
            check("b", "pending"),
            check("c", "cancel"),
        ]);
        assert_eq!(
            (state, failed.clone()),
            (CiState::Failed, vec!["a".into(), "c".into()])
        );
        assert_eq!(ci_refusal(7, &[]), None);
        let many: Vec<String> = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
        assert_eq!(
            ci_refusal(7, &many).as_deref(),
            Some("#7's checks failed (a, b, c and 2 more): review it once its CI passes")
        );
    }
    use crate::feature::{Repo, Status};
    use std::path::PathBuf;

    fn view(author: &str, cross: bool) -> View {
        serde_json::from_str(&format!(
            r#"{{"number":12,"title":" Fix login ","body":"Steps","author":{{"login":"{author}"}},
               "baseRefName":"main","headRefName":"fix-login","headRefOid":"abcdef1234",
               "isCrossRepository":{cross},"url":"https://github.com/o/r/pull/12",
               "state":"OPEN","isDraft":false}}"#
        ))
        .unwrap()
    }

    #[test]
    fn reads_whose_it_is() {
        let d = details_of(view("Ann", false), "github.com", "o/r", "ann");
        assert!(d.pull.mine && d.pull.own() && d.is_open());
        assert_eq!(d.pull.branch(), "fix-login");
        assert_eq!(d.pull.pushed_ref(), "origin/fix-login");
        let fork = details_of(view("ann", true), "github.com", "o/r", "ann");
        assert!(fork.pull.mine && !fork.pull.own());
        assert_eq!(fork.pull.branch(), "gerdr/pr-12");
        let theirs = details_of(view("bob", false), "github.com", "o/r", "ann");
        assert!(!theirs.pull.mine);
        assert_eq!(theirs.pull.pushed_ref(), "refs/gerdr/pr/12");
        // Nobody known signed in: someone else's.
        assert!(
            !details_of(view("", false), "github.com", "o/r", "")
                .pull
                .mine
        );
    }

    #[test]
    fn tells_new_commits_and_its_end() {
        let mut pull = details_of(view("bob", false), "github.com", "o/r", "ann").pull;
        let read = |head: &str, base: &str, state: &str, at| Remote {
            at,
            head_sha: head.into(),
            base_ref: base.into(),
            state: state.into(),
            checks: Vec::new(),
        };
        assert_eq!(
            Change::Pull,
            pull.take_remote(read("abcdef1234", "main", "OPEN", 1))
        );
        assert_eq!(pull.moved(), None);
        // Read again the same later: kept from when it was first so.
        assert_eq!(
            Change::Nothing,
            pull.take_remote(read("abcdef1234", "main", "OPEN", 2))
        );
        assert_eq!(pull.remote.as_ref().map(|r| r.at), Some(1));
        assert_eq!(
            Change::Pull,
            pull.take_remote(read("ffff", "main", "OPEN", 3))
        );
        assert_eq!(pull.moved().map(|r| r.head_sha.as_str()), Some("ffff"));
        pull.moved_to("ffff", "main");
        assert_eq!(pull.moved(), None);
        // Retargeted is moved too.
        assert_eq!(
            Change::Pull,
            pull.take_remote(read("ffff", "dev", "OPEN", 4))
        );
        assert!(pull.moved().is_some());
        assert_eq!(
            Change::Pull,
            pull.take_remote(read("ffff", "dev", "MERGED", 5))
        );
        assert_eq!(pull.moved(), None);
        assert!(pull.ended().is_some_and(Remote::merged));
    }

    #[test]
    fn its_checks_say_how_verify_goes() {
        let check = |state, link: Option<&str>| CiCheck {
            name: "test".into(),
            state,
            link: link.map(str::to_owned),
        };
        let mut pull = details_of(view("bob", false), "github.com", "o/r", "ann").pull;
        assert_eq!(pull.ci(), None);
        let mut remote = Remote {
            at: 1,
            head_sha: "abcdef1234".into(),
            base_ref: "main".into(),
            state: "OPEN".into(),
            checks: vec![check(CiState::Running, None)],
        };
        assert_eq!(pull.take_remote(remote.clone()), Change::Pull);
        assert_eq!(pull.ci().map(|c| c.verdict()), Some(Verdict::Running));
        let run = "https://github.com/o/r/actions/runs/77/job/9";
        remote.checks = vec![
            check(CiState::Passed, None),
            check(CiState::Failed, Some(run)),
            check(
                CiState::Failed,
                Some("https://github.com/o/r/actions/runs/77/job/10"),
            ),
            check(CiState::Failed, Some("https://ci.example/build/5")),
        ];
        assert_eq!(pull.take_remote(remote.clone()), Change::Checks);
        let ci = pull.ci().unwrap();
        assert_eq!((ci.total, ci.passed, ci.failed), (4, 1, 3));
        assert_eq!(ci.verdict(), Verdict::Failed);
        assert_eq!(rerun_ids(pull.checks().unwrap()), vec![77]);
        remote.checks = vec![check(CiState::Passed, None)];
        pull.take_remote(remote.clone());
        assert_eq!(pull.ci().map(|c| c.verdict()), Some(Verdict::Passed));
        assert_eq!(Ci::of(&[]).verdict(), Verdict::None);
        // Checks of a head not reviewed say nothing of it.
        remote.head_sha = "ffff".into();
        pull.take_remote(remote);
        assert_eq!(pull.ci(), None);
        assert_eq!(pull.checks_url(), "https://github.com/o/r/pull/12/checks");
    }

    #[test]
    fn a_forks_address_follows_origins() {
        let fork = |origin| fork_url(origin, "o/r", "f/r");
        assert_eq!(
            fork("git@github.com:o/r.git").as_deref(),
            Some("git@github.com:f/r.git")
        );
        assert_eq!(
            fork("https://github.com/O/R").as_deref(),
            Some("https://github.com/f/r")
        );
        assert_eq!(
            fork("https://github.com/o/r/").as_deref(),
            Some("https://github.com/f/r/")
        );
        assert_eq!(fork("https://github.com/o/other.git"), None);
        let mut pull = details_of(view("bob", true), "github.com", "o/r", "ann").pull;
        assert!(!pull.works_here());
        pull.fix_here = true;
        pull.head_repo = "bob/r".into();
        assert!(pull.works_here());
        assert_eq!(
            pull.push_remote("git@github.com:o/r.git").as_deref(),
            Some("git@github.com:bob/r.git")
        );
        pull.cross_repo = false;
        assert_eq!(pull.push_remote("whatever").as_deref(), Some("origin"));
    }

    #[test]
    fn fixing_here_opens_ai_review_for_its_wanted_findings() {
        use crate::feature::review_import::{AiReview, Finding, FindingState};
        let pull = details_of(view("bob", false), "github.com", "o/r", "ann").pull;
        let mut f = Feature {
            kind: Kind::PrReview(vec![pull]),
            ..Feature::default()
        };
        while f.current().is_some_and(|at| at <= Stage::AiReview) {
            f.tick(0, "gerdr", None);
        }
        let wanted = Finding {
            state: FindingState::Fix,
            ..Finding::default()
        };
        f.review = Some(AiReview {
            posts: true,
            findings: vec![wanted],
            ..AiReview::default()
        });
        // To comment on GitHub, it holds nothing up.
        assert!(!f.findings_wait_again(1));
        assert_eq!(f.current(), Some(Stage::CodeReview));
        f.pulls_mut()[0].fix_here = true;
        f.review.as_mut().unwrap().posts = false;
        assert!(f.findings_wait_again(1));
        assert_eq!(f.current(), Some(Stage::AiReview));
        assert!(!f.findings_wait_again(2));
    }

    #[test]
    fn names_its_repository_for_gh() {
        assert_eq!(repo_arg("github.com", "o/r"), "o/r");
        assert_eq!(repo_arg("git.corp", "o/r"), "git.corp/o/r");
    }

    #[test]
    fn brief_says_what_it_is() {
        let d = details_of(view("bob", false), "github.com", "o/r", "ann");
        let text = brief(&d);
        assert!(text.starts_with("# Fix login\n"));
        assert!(text.contains("[#12](https://github.com/o/r/pull/12) by @bob"));
        assert!(text.ends_with("Steps\n"));
        assert_eq!(title(&d), "#12 Fix login");
    }

    /// The record of the review of `d` made on code `patch`, if read.
    fn review_of(d: &Details, patch: Option<&str>) -> Feature {
        let root = Root {
            path: PathBuf::from("/r"),
            multi: false,
            repos: Vec::new(),
            home: None,
        };
        let created = Created {
            repos: vec![Repo {
                name: "r".into(),
                main: "/r".into(),
                base: "origin/main".into(),
                base_commit: "b".into(),
                worktree: "/r/.features/pr-12".into(),
                touched: true,
                branch: Some("gerdr/pr-12".into()),
                project: None,
            }],
            dir: "/r/.features/pr-12".into(),
            ignores: Vec::new(),
            links: Vec::new(),
        };
        record("p", &root, created, std::slice::from_ref(d), patch, 5)
    }

    #[test]
    fn code_changed_here_goes_through_verify() {
        // The user's own: its fixes are made here.
        let d = details_of(view("ann", false), "github.com", "o/r", "ann");
        let mut f = review_of(&d, Some("p1"));
        assert_eq!(f.current(), Some(Stage::AiReview));
        assert!(f.verified_by_ci());
        assert!(f.authors(Stage::Build) && !f.authors(Stage::Verify));
        assert_eq!(f.locked_by(Stage::Build, |_| false), Some(REVIEW_FROM));
        f.tick(6, "you", Some("p1"));
        // Its fixes land: Verify runs here on them, Build its author's still.
        assert_eq!(f.invalidate("p2", 7), Some(Stage::Verify));
        assert_eq!(f.current(), Some(Stage::Verify));
        assert_eq!(f.marks[&Stage::Build].patch.as_deref(), Some("p2"));
        assert!(!f.verified_by_ci());
        f.tick(8, "gerdr", Some("p2"));
        assert!(!f.verified_by_ci());
        assert_eq!(f.current(), Some(Stage::AiReview));
        // GitHub moves its head: its CI's again, the review goes over it.
        f.tick(9, "you", Some("p2"));
        f.head_moved(10);
        assert!(f.verified_by_ci());
        assert_eq!(f.invalidate("p3", 11), Some(Stage::AiReview));
        assert_eq!(f.marks[&Stage::Verify].patch.as_deref(), Some("p3"));
        assert_eq!(f.marks[&Stage::Verify].by, BY);
        assert_eq!(f.stale("p3"), None);
        // Made before its code could be read: the first reading is its CI's.
        let mut unread = review_of(&d, None);
        assert_eq!(unread.invalidate("p1", 6), Some(Stage::AiReview));
        assert_eq!(unread.marks[&Stage::Verify].patch.as_deref(), Some("p1"));
        assert!(unread.verified_by_ci());
    }

    #[test]
    fn a_new_head_is_reviewed_again_by_a_fresh_reviewer() {
        use crate::feature::{agents::StageRun, run::Phase};
        // Someone else's, reviewed and shipped as comments, then reopened.
        let d = details_of(view("bob", false), "github.com", "o/r", "ann");
        let mut f = review_of(&d, Some("p1"));
        let gate = StageRun {
            n: 1,
            pane: Some("w1:p1".into()),
            phase: Phase::Gate { at: 6 },
            ..StageRun::default()
        };
        f.runs.insert(Stage::AiReview, gate);
        for at in 6..9 {
            f.tick(at, "you", Some("p1"));
        }
        assert_eq!(f.current(), Some(Stage::Ship));
        f.head_moved(10);
        assert_eq!(f.current(), Some(Stage::AiReview));
        assert!(f.marks.contains_key(&Stage::Verify));
        // Run 1's chat read older code: a fresh one reviews.
        assert!(f.reviews_new_head());
        let gone = f.runs.get_mut(&Stage::AiReview).unwrap();
        gone.phase = Phase::default();
        gone.pane = None;
        assert!(f.reviews_new_head());
        // One at work keeps it.
        f.runs.get_mut(&Stage::AiReview).unwrap().pane = Some("w1:p1".into());
        assert!(!f.reviews_new_head());
    }

    #[test]
    fn record_starts_at_ai_review() {
        let d = details_of(view("bob", false), "github.com", "o/r", "ann");
        let mut f = review_of(&d, Some("p1"));
        assert_eq!(f.slug, "pr-12");
        assert_eq!(f.branch(), "gerdr/pr-12");
        assert_eq!(f.current(), Some(Stage::AiReview));
        assert_eq!(f.stages(), &STAGES);
        assert_eq!(f.marks[&Stage::Build].patch.as_deref(), Some("p1"));
        assert_eq!(f.marks[&Stage::Verify].patch.as_deref(), Some("p1"));
        assert_eq!(f.marks[&Stage::Plan].patch, None);
        // Someone else's, fixed on GitHub: Verify is its CI's alone.
        assert!(f.authors(Stage::Verify));
        assert_eq!(f.locked_by(Stage::Verify, |_| false), Some(REVIEW_FROM));
        // New code: its author built it and its CI verifies it, so only the
        // review goes again.
        f.tick(6, "you", Some("p1"));
        assert_eq!(f.current(), Some(Stage::CodeReview));
        assert_eq!(f.invalidate("p2", 7), Some(Stage::AiReview));
        assert_eq!(f.current(), Some(Stage::AiReview));
        assert_eq!(f.marks[&Stage::Build].patch.as_deref(), Some("p2"));
        assert_eq!(f.marks[&Stage::Verify].patch.as_deref(), Some("p2"));
        assert_eq!(f.stale("p2"), None);
        assert_eq!(f.status, Status::Open);
        // Saved and read back, it is still a review.
        let json = serde_json::to_string(&f).unwrap();
        assert!(json.contains("\"pr-review\""));
        let back: Feature = serde_json::from_str(&json).unwrap();
        assert_eq!(back.pull(), f.pull());
        // A feature's record says nothing of it.
        let plain = serde_json::to_string(&Feature::default()).unwrap();
        assert!(!plain.contains("kind"));
        assert_eq!(f.pull_of("r").map(|p| p.number), Some(12));
        assert_eq!(f.pull_of("other"), None);
        // A record of one from before: one alone, unnamed, its first
        // repository's.
        let mut old = serde_json::to_value(&f).unwrap();
        let one = old["kind"]["pr-review"][0].clone();
        old["kind"]["pr-review"] = one;
        old["kind"]["pr-review"]["repo"] = serde_json::Value::Null;
        old["kind"]["pr-review"]
            .as_object_mut()
            .unwrap()
            .remove("repo");
        let read: Feature = serde_json::from_value(old).unwrap();
        assert_eq!(read.pulls().len(), 1);
        assert_eq!(read.pull_of("r").map(|p| p.number), Some(12));
    }

    #[test]
    fn several_pull_requests_are_told_together() {
        let remote = |head: &str, state: &str, at, checks| Remote {
            at,
            head_sha: head.into(),
            base_ref: "main".into(),
            state: state.into(),
            checks,
        };
        let check = |state| CiCheck {
            name: "test".into(),
            state,
            link: None,
        };
        let pull = |repo: &str, number| PullRef {
            repo: repo.into(),
            number,
            head_sha: "aaa".into(),
            base_ref: "main".into(),
            ..PullRef::default()
        };
        let mut f = Feature {
            kind: Kind::PrReview(vec![pull("api", 12), pull("web", 13)]),
            ..Feature::default()
        };
        // CI waits for both to be read.
        f.pulls_mut()[0].take_remote(remote("aaa", "OPEN", 1, vec![check(CiState::Passed)]));
        assert_eq!(f.pr_ci(), None);
        f.pulls_mut()[1].take_remote(remote("aaa", "OPEN", 1, vec![check(CiState::Failed)]));
        let ci = f.pr_ci().unwrap();
        assert_eq!((ci.total, ci.passed, ci.failed), (2, 1, 1));
        assert_eq!(f.pr_checks().len(), 2);
        // Either moving is new commits.
        assert_eq!(f.pr_moved(), None);
        f.pulls_mut()[1].take_remote(remote("bbb", "OPEN", 2, Vec::new()));
        assert_eq!(f.pr_moved().map(|(p, _)| p.number), Some(13));
        // Ended only once both did: the later.
        f.pulls_mut()[0].take_remote(remote("aaa", "MERGED", 3, Vec::new()));
        assert_eq!(f.pr_ended(), None);
        f.pulls_mut()[1].take_remote(remote("bbb", "CLOSED", 4, Vec::new()));
        assert_eq!(f.pr_ended().map(|r| r.at), Some(4));
    }

    #[test]
    fn lists_yours_first_then_the_newest() {
        let listed: Vec<ListView> = serde_json::from_str(
            r#"[{"number":3,"title":" Old ","headRefName":"a","author":{"login":"bob"}},
               {"number":9,"title":"New","headRefName":"b","author":{"login":"bob"},"isDraft":true},
               {"number":5,"title":"Mine","headRefName":"c","author":{"login":"Ann"}}]"#,
        )
        .unwrap();
        let all = listed_pulls(listed, "ann");
        let order: Vec<(u64, bool)> = all.iter().map(|p| (p.number, p.mine)).collect();
        assert_eq!(order, vec![(5, true), (9, false), (3, false)]);
        assert_eq!(all[2].title, "Old");
        assert!(all[1].draft);
    }

    #[test]
    fn a_wanted_pull_request_the_list_lacks_is_read() {
        let listed = |n: u64| OpenPull {
            number: n,
            ..Default::default()
        };
        let pulls = [listed(3)];
        let wanted = |n: u64| ("GitHub.com".to_owned(), "O/R".to_owned(), n);
        let lacks = |w: Option<&(String, String, u64)>, slug: &str| {
            unlisted_wanted(&pulls, w, "github.com", slug)
        };
        assert_eq!(lacks(Some(&wanted(12)), "o/r"), Some(12));
        assert_eq!(lacks(Some(&wanted(3)), "o/r"), None);
        assert_eq!(lacks(Some(&wanted(12)), "o/other"), None);
        assert_eq!(lacks(None, "o/r"), None);
        let read = |state: &str| Details {
            pull: PullRef {
                number: 12,
                title: "Fix".into(),
                ..Default::default()
            },
            state: state.into(),
            ..Default::default()
        };
        assert_eq!(listed_from(read("OPEN")).title, "Fix");
        assert_eq!(listed_from(read("MERGED")).title, "Fix (merged)");
    }

    #[test]
    fn a_pull_requests_section_leaves_the_brief() {
        let details = |n: u64, body: &str| Details {
            pull: PullRef {
                number: n,
                url: format!("https://github.com/o/r/pull/{n}"),
                head_ref: "fix".into(),
                base_ref: "main".into(),
                ..PullRef::default()
            },
            title: format!("Change {n}"),
            body: body.into(),
            ..Details::default()
        };
        // The middle one's body has a heading of its own.
        let all = [
            details(1, "One."),
            details(2, "# Steps\n\nTwo."),
            details(3, "Three."),
        ];
        let text = briefs(&all);
        let url = |n| format!("https://github.com/o/r/pull/{n}");
        let without = brief_without(&text, &url(2)).unwrap();
        assert_eq!(without, briefs(&[all[0].clone(), all[2].clone()]));
        assert_eq!(brief_without(&text, &url(3)).unwrap(), briefs(&all[..2]));
        assert_eq!(brief_without(&text, &url(1)).unwrap(), briefs(&all[1..]));
        assert_eq!(brief_without(&text, &url(9)), None);
    }

    #[test]
    fn a_reviews_own_title_follows_its_pull_requests() {
        let view = |n: u64, title: &str| {
            let mut d = details_of(view("bob", false), "github.com", "o/r", "ann");
            d.pull.number = n;
            d.pull.title = title.into();
            d.title = title.into();
            d
        };
        let all = [view(12, "Fix login"), view(14, "Show the error")];
        let mut f = Feature {
            kind: Kind::PrReview(all.iter().map(|d| d.pull.clone()).collect()),
            ..Feature::default()
        };
        assert_eq!(f.auto_title().as_deref(), Some("#12 Fix login +1"));
        assert_eq!(f.auto_title(), Some(title_of(&all)));
        f.pulls_mut()[0].title.clear();
        assert_eq!(f.auto_title(), None);
        // Read from GitHub, it keeps the title, trimmed.
        assert_eq!(
            details_of(view_of(" Fix "), "github.com", "o/r", "")
                .pull
                .title,
            "Fix"
        );
    }

    fn view_of(title: &str) -> View {
        let mut v = view("bob", false);
        v.title = title.into();
        v
    }
}
