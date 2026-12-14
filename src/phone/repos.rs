//! A project's repositories on the web: where each stands, switching its
//! main worktree to another branch or a new one, pull (fast-forward only),
//! push (never forced, asked first), its uncommitted changes as a
//! read-only diff, and committing all of them. Nothing here stashes or
//! discards: that stays in a gerdr window's repositories panel. The flow daemon does the git
//! work (ADR 0026), its checks the same as a window's.

use std::path::Path;

use serde_json::{Value, json};

use super::{Reply, flow_link, project_of, refused};
use crate::{
    feature::layout::Found,
    features::stages::code_review_flow::{FILE_LINES, binary, hunks_json},
    git::{
        self, GitStatus, InProgress,
        diff_read::Got,
        repos::{BatchKind, Job, RepoEvent, batches::Task},
        runner::{Failed, Failure, Pull, Verdict},
        work::Work,
    },
    projects::run_commands::Ask,
};

/// What a stopped operation is called.
fn op_name(op: InProgress) -> &'static str {
    match op {
        InProgress::Merge => "a merge",
        InProgress::Rebase { .. } => "a rebase",
        InProgress::CherryPick => "a cherry-pick",
        InProgress::Revert => "a revert",
    }
}

/// Have the flow daemon do `work`, and wait for what it comes to.
fn ask(work: Work) -> Result<RepoEvent, String> {
    #[cfg(test)]
    return crate::git::work::wait(work).ok_or_else(|| "no answer".into());
    #[cfg(not(test))]
    super::flow_link::git(work)
}

/// The status of the checkout at `dir`; none when it isn't one, or the
/// flow daemon couldn't read it.
fn status(dir: &Path) -> Option<GitStatus> {
    let dirs = vec![dir.to_owned()];
    match ask(Work::Status { dirs }) {
        Ok(RepoEvent::Status { mut git, .. }) => git.remove(dir),
        Ok(other) => {
            tracing::warn!("web: a status read told {other:?}");
            None
        }
        Err(why) => {
            tracing::warn!("web: reading {}: {why}", dir.display());
            None
        }
    }
}

/// Run `kind` in the checkout at `dir`, standing as `status`: done, or how
/// it failed.
fn run(dir: &Path, status: &GitStatus, kind: BatchKind) -> Result<(), Failed> {
    run_on(dir, status, kind, Vec::new())
}

/// `run`, for a batch on `files` (a commit's).
fn run_on(dir: &Path, status: &GitStatus, kind: BatchKind, files: Vec<String>) -> Result<(), Failed> {
    let job = Job {
        root: dir.to_owned(),
        files,
    };
    let tasks = vec![Task::new(0, kind, job, status, None)];
    let stopped = |why: String| Failed {
        failure: Failure::Other,
        why,
        log: Vec::new(),
    };
    match ask(Work::Batch { id: 0, tasks }) {
        Ok(RepoEvent::Finished { result, .. }) => result.map(|_| ()),
        Ok(other) => Err(stopped(format!("git told {other:?}"))),
        Err(why) => Err(stopped(why)),
    }
}

/// The check a window makes before `kind` in the checkout at `dir`.
fn check(dir: &Path, status: &GitStatus, kind: BatchKind) -> Verdict {
    let job = Job {
        root: dir.to_owned(),
        files: Vec::new(),
    };
    let asked = Work::Check {
        id: 0,
        kind,
        jobs: vec![job],
        found: Vec::new(),
        probes: vec![(dir.to_owned(), status.clone())],
        fetches: Vec::new(),
    };
    match ask(asked) {
        Ok(RepoEvent::Checked { mut verdicts, .. }) => verdicts
            .pop()
            .map_or(Verdict::Blocked("nothing was checked".into()), |(_, v)| v),
        Ok(other) => Verdict::Blocked(format!("the check told {other:?}")),
        Err(why) => Verdict::Blocked(why),
    }
}

/// Repository `r` as the project page lists it.
pub(super) fn line(r: &Found, shown: &str) -> Value {
    let Some(status) = status(&r.main) else {
        return json!({ "name": r.name, "folder": shown, "error": "Not a git repository" });
    };
    json!({
        "name": r.name,
        "folder": shown,
        "branch": status.branch,
        "upstream": status.upstream,
        "ahead": status.ahead,
        "behind": status.behind,
        "changes": status.changes.len(),
        "op": status.op.map(op_name),
        "remote": status.remote,
    })
}

/// Project `id`'s repository `name`: its main worktree's folder.
fn repo_of(id: &str, name: &str) -> Result<Found, Reply> {
    let project = project_of(id)?;
    let root = crate::features::project_root(&project).map_err(refused)?;
    let repo = root.repos.into_iter().find(|r| r.name == name);
    repo.ok_or_else(|| Reply::error(404, "No such repository"))
}

/// The branches to switch to: the local ones, then the remote's not here,
/// each lot newest first.
fn branches(status: &GitStatus) -> Vec<Value> {
    let newest = |names: &mut Vec<&String>| {
        names.sort_by_key(|n| std::cmp::Reverse(status.branch_times.get(*n).copied()));
    };
    let mut local: Vec<&String> = status.local_branches.iter().collect();
    let mut remote: Vec<&String> = (status.remote_branches.iter())
        .filter(|b| !status.local_branches.contains(b))
        .collect();
    newest(&mut local);
    newest(&mut remote);
    let row = |name: &String, remote: bool| json!({ "name": name, "remote": remote, "here": status.branch.as_ref() == Some(name) });
    (local.into_iter().map(|n| row(n, false)))
        .chain(remote.into_iter().map(|n| row(n, true)))
        .collect()
}

/// Repository `name`'s page: where it stands, its branches and its
/// changed files; of file `file`, its hunks too.
pub(super) fn page(id: &str, name: &str, file: &str) -> Reply {
    read(id, name, Some(file)).map_or_else(|reply| reply, |page| Reply::json(&page))
}

/// The names of project `id`'s repositories.
pub(super) fn names(id: &str) -> Result<Vec<String>, String> {
    let project = project_of(id).map_err(|_| "No such project".to_owned())?;
    let root = crate::features::project_root(&project)?;
    Ok(root.repos.into_iter().map(|r| r.name).collect())
}

/// What `page` answers: of file `file` its hunks; with none, of every
/// file not too big to show.
pub(super) fn read(id: &str, name: &str, file: Option<&str>) -> Result<Value, Reply> {
    let repo = repo_of(id, name)?;
    let Some(status) = status(&repo.main) else {
        return Err(Reply::error(404, "Not a git repository"));
    };
    let read = Work::Diffs {
        root: repo.main.clone(),
        changes: status.changes.clone(),
        head: None,
        last: None,
        ticket: 0,
    };
    let diffs = match ask(read) {
        Ok(RepoEvent::Diffs {
            got: Got::Fresh(_, files),
            ..
        }) => files,
        Ok(_) => Vec::new(),
        Err(why) => return Err(refused(why)),
    };
    let files: Vec<Value> = (diffs.iter())
        .map(|d| {
            let mut out = json!({
                "path": d.path,
                "orig": d.orig,
                "code": d.code.to_string(),
                "added": d.added,
                "removed": d.removed,
                "binary": binary(d),
                "notes": d.notes,
            });
            let lines: usize = d.hunks.iter().map(|h| h.lines.len()).sum();
            out["lines"] = lines.into();
            out["too_big"] = (lines > FILE_LINES).into();
            if file.is_none_or(|f| d.path == f) && !binary(d) && lines <= FILE_LINES {
                out["hunks"] = hunks_json(d);
            }
            out
        })
        .collect();
    let mut out = line(&repo, &super::manage::shown(&repo.main));
    out["branches"] = json!(branches(&status));
    out["files"] = json!(files);
    Ok(out)
}

/// Why repository `name` can't commit all its changes as `msg` now, if
/// it can't.
fn commit_refusal(name: &str, status: &GitStatus, msg: &str) -> Option<String> {
    if msg.is_empty() {
        return Some("Write the commit's message".into());
    }
    if status.changes.is_empty() {
        return Some(format!("{name} has nothing to commit"));
    }
    if let Some(op) = status.op {
        return Some(format!("{name} has {} stopped half-way: finish it in a gerdr window", op_name(op)));
    }
    if status.changes.iter().any(|c| c.code == 'U') {
        return Some(format!("{name} has conflicts: resolve them in a gerdr window"));
    }
    None
}

/// Why repository `name` can't switch to `branch` now, if it can't: as
/// it stands, then the check a window makes.
fn switch_refusal(dir: &Path, name: &str, status: &GitStatus, branch: &str) -> Option<String> {
    if let Some(op) = status.op {
        let op = op_name(op);
        return Some(format!(
            "{name} has {op} stopped half-way: finish it in a gerdr window"
        ));
    }
    if status.branch.as_deref() == Some(branch) {
        return Some(format!("{name} is on {branch} already"));
    }
    let known = |all: &[String]| all.iter().any(|b| b == branch);
    if !known(&status.local_branches) && !known(&status.remote_branches) {
        return Some(format!("{name} has no branch {branch}"));
    }
    match check(dir, status, BatchKind::Branch(branch.to_owned())) {
        Verdict::Blocked(why) => Some(format!("{name}: {why}")),
        _ => None,
    }
}

/// Why a new branch `branch` can't be made in repository `name`.
fn create_refusal(name: &str, status: &GitStatus, branch: &str) -> Option<String> {
    if let Some(op) = status.op {
        let op = op_name(op);
        return Some(format!(
            "{name} has {op} stopped half-way: finish it in a gerdr window"
        ));
    }
    if let Some(why) = git::repos::branch_name_problem(branch) {
        return Some(format!("Not a branch name: {why}"));
    }
    let known = |all: &[String]| all.iter().any(|b| b == branch);
    (known(&status.local_branches) || known(&status.remote_branches))
        .then(|| format!("There is a branch {branch} already: switch to it"))
}

/// A git operation's failure as the page says it.
fn failed(failed: Failed) -> String {
    match failed.failure {
        Failure::CheckedOut(at) => format!("It is checked out in {}", super::manage::shown(&at)),
        Failure::Diverged => {
            "The branch and its upstream both have new commits: pull in a gerdr window".into()
        }
        Failure::Rejected => {
            "The remote has new commits: pull them, or merge them in a gerdr window, first".into()
        }
        Failure::Auth => "git wants a login: push or pull once from a terminal".into(),
        Failure::Blocked(why) if why == "no upstream" => "The branch has no upstream".into(),
        Failure::Blocked(why) if why == "detached HEAD" => "It is on no branch".into(),
        Failure::Blocked(why) if why == "no remote" => "It has no remote to push to".into(),
        _ => failed.why,
    }
}

/// The run commands of repository `name` running now: started before a
/// switch or pull, they still run what was there.
fn running_in(id: &str, name: &str) -> Vec<Value> {
    let Ok(standing) = flow_link::run_commands(id, Ask::Standing) else {
        return Vec::new();
    };
    let all = standing["commands"].as_array().cloned().unwrap_or_default();
    (all.into_iter())
        .filter(|c| {
            c["repo"] == name && matches!(c["state"].as_str(), Some("running" | "starting"))
        })
        .map(|c| json!({ "id": c["id"], "command": c["command"] }))
        .collect()
}

/// Do `what` (switch, create, pull, push) to project `id`'s repository
/// `name`; `branch` for a switch or a new one. A push asks first.
pub(super) fn act(id: &str, name: &str, what: &str, branch: &str, msg: &str, confirm: bool) -> Reply {
    let repo = match repo_of(id, name) {
        Ok(repo) => repo,
        Err(reply) => return reply,
    };
    let dir = repo.main.as_path();
    let Some(status) = status(dir) else {
        return refused(format!("Couldn't read {name}"));
    };
    let on = status.branch.clone().unwrap_or_default();
    let (ran, said) = match what {
        "switch" => {
            if let Some(why) = switch_refusal(dir, name, &status, branch) {
                return refused(why);
            }
            (
                run(dir, &status, BatchKind::Branch(branch.to_owned())),
                format!("{name} is on {branch}"),
            )
        }
        "create" => {
            if let Some(why) = create_refusal(name, &status, branch) {
                return refused(why);
            }
            let said = format!("{name} is on the new branch {branch}");
            (
                run(dir, &status, BatchKind::Branch(branch.to_owned())),
                said,
            )
        }
        "pull" => (
            run(dir, &status, BatchKind::Pull(Pull::FastForward)),
            format!("Pulled {on}"),
        ),
        "commit" => {
            if let Some(why) = commit_refusal(name, &status, msg) {
                return refused(why);
            }
            // Both paths of a rename, as a window's checked files.
            let files = (status.changes.iter())
                .flat_map(|c| std::iter::once(c.path.clone()).chain(c.orig.clone()))
                .collect();
            let commit = BatchKind::Commit { msg: msg.to_owned(), push: false };
            (run_on(dir, &status, commit, files), format!("Committed to {on}"))
        }
        "push" => {
            if status.upstream.is_some() && status.ahead == 0 {
                return refused(format!("{on} has no commits to push"));
            }
            if !confirm {
                let remote = status.remote.clone().unwrap_or_else(|| "its remote".into());
                let body = match status.upstream {
                    Some(_) if status.ahead == 1 => format!("1 commit of {name} goes to {remote}."),
                    Some(_) => format!("{} commits of {name} go to {remote}.", status.ahead),
                    None => format!("{on} goes to {remote} as a new branch."),
                };
                let asks = json!({ "title": format!("Push {on}?"), "body": body, "go": "Push" });
                return Reply::json(&json!({ "said": [], "asks": asks }));
            }
            let push = BatchKind::Push { force: false };
            (run(dir, &status, push), format!("Pushed {on}"))
        }
        _ => return Reply::error(400, "Bad request"),
    };
    if let Err(why) = ran {
        return refused(failed(why));
    }
    // A push or a commit changes nothing the commands run.
    let restart = match what {
        "push" | "commit" => Vec::new(),
        _ => running_in(id, name),
    };
    Reply::json(&json!({
        "said": [{ "text": said, "level": "success" }],
        "restart": restart,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn a_switch_is_refused_with_its_reason() {
        let tmp = crate::projects::fixtures::TempDir::new();
        let dir = &tmp.0.join("r");
        std::fs::create_dir(dir).unwrap();
        git(dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a"), "1").unwrap();
        git(dir, &["add", "a"]);
        git(dir, &["commit", "-qm", "one"]);
        git(dir, &["branch", "other"]);
        git(dir, &["switch", "-q", "other"]);
        std::fs::write(dir.join("a"), "2").unwrap();
        git(dir, &["commit", "-qam", "two"]);
        git(dir, &["switch", "-q", "main"]);
        let status = || status(dir).unwrap();
        let why = |b: &str| switch_refusal(dir, "api", &status(), b);
        assert_eq!(why("main").as_deref(), Some("api is on main already"));
        assert_eq!(why("nope").as_deref(), Some("api has no branch nope"));
        assert_eq!(why("other"), None);
        // A change the switch would lose.
        std::fs::write(dir.join("a"), "3").unwrap();
        assert_eq!(
            why("other").as_deref(),
            Some("api: a differ on other: commit or stash them first")
        );
        std::fs::write(dir.join("a"), "1").unwrap();
        // Switched: the daemon's batch did it.
        assert_eq!(
            run(dir, &status(), BatchKind::Branch("other".into())),
            Ok(())
        );
        assert_eq!(status().branch.as_deref(), Some("other"));
        git(dir, &["switch", "-q", "main"]);
        // A new branch: a name taken, or not a name.
        assert!(create_refusal("api", &status(), "other").is_some());
        assert!(create_refusal("api", &status(), "a b").is_some());
        assert_eq!(create_refusal("api", &status(), "feat/x"), None);
        // Commit all: a message, and something to commit.
        assert_eq!(commit_refusal("api", &status(), "x").as_deref(), Some("api has nothing to commit"));
        std::fs::write(dir.join("b"), "new").unwrap();
        assert_eq!(commit_refusal("api", &status(), "").as_deref(), Some("Write the commit's message"));
        assert_eq!(commit_refusal("api", &status(), "add b"), None);
        let commit = BatchKind::Commit { msg: "add b".into(), push: false };
        assert_eq!(run_on(dir, &status(), commit, vec!["b".into()]), Ok(()));
        assert!(status().changes.is_empty());
    }
}
