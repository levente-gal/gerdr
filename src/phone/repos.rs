//! A project's repositories on the web: where each stands, switching its
//! main worktree to another branch or a new one, pull (fast-forward only),
//! push (never forced, asked first), and its uncommitted changes as a
//! read-only diff. Nothing here commits, stashes or discards: that stays
//! in a gerdr window's repositories panel.

use std::path::Path;

use serde_json::{Value, json};

use super::{Reply, flow_link, project_of, refused};
use crate::{
    feature::layout::Found,
    features::stages::code_review_flow::{FILE_LINES, binary, hunks_json},
    git::{
        self, GitStatus, InProgress,
        runner::{self, Failed, Failure, Pull},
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

/// Repository `r` as the project page lists it.
pub(super) fn line(r: &Found, shown: &str) -> Value {
    let Some(status) = git::status(&r.main) else {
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
    let repo = match repo_of(id, name) {
        Ok(repo) => repo,
        Err(reply) => return reply,
    };
    let Some(status) = git::status(&repo.main) else {
        return Reply::error(404, "Not a git repository");
    };
    let (diffs, _) = runner::repo_diff_read(&repo.main, &status.changes, None);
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
            if d.path == file && !binary(d) && lines <= FILE_LINES {
                out["hunks"] = hunks_json(d);
            }
            out
        })
        .collect();
    let mut out = line(&repo, &super::manage::shown(&repo.main));
    out["remote"] = json!(status.remote);
    out["branches"] = json!(branches(&status));
    out["files"] = json!(files);
    Reply::json(&out)
}

/// `paths`, named: the first three and how many more.
fn files(paths: &[String]) -> String {
    let mut said = paths.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if paths.len() > 3 {
        said += &format!(" and {} more", paths.len() - 3);
    }
    said
}

/// Why repository `name` can't switch to `branch` now, if it can't.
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
    if let Some(at) = git::checked_out_in(dir, branch) {
        let at = super::manage::shown(&at);
        return Some(format!("{branch} is checked out in {at}"));
    }
    let dirty: Vec<String> = status.changes.iter().map(|c| c.path.clone()).collect();
    let target = match known(&status.local_branches) {
        true => branch.to_owned(),
        false => format!("{}/{branch}", status.remote.as_deref().unwrap_or("origin")),
    };
    let blockers = runner::switch_blockers(dir, &target, &dirty);
    (!blockers.is_empty()).then(|| {
        let (files, verb) = (
            files(&blockers),
            if blockers.len() == 1 {
                "differs"
            } else {
                "differ"
            },
        );
        format!("{files} {verb} on {branch}: commit or stash in a gerdr window first")
    })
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
pub(super) fn act(id: &str, name: &str, what: &str, branch: &str, confirm: bool) -> Reply {
    let repo = match repo_of(id, name) {
        Ok(repo) => repo,
        Err(reply) => return reply,
    };
    let dir = repo.main.as_path();
    let Some(status) = git::status(dir) else {
        return refused(format!("Couldn't read {name}"));
    };
    let on = status.branch.clone().unwrap_or_default();
    let (ran, said) = match what {
        "switch" => {
            if let Some(why) = switch_refusal(dir, name, &status, branch) {
                return refused(why);
            }
            (
                runner::switch_or_create(dir, branch),
                format!("{name} is on {branch}"),
            )
        }
        "create" => {
            if let Some(why) = create_refusal(name, &status, branch) {
                return refused(why);
            }
            let said = format!("{name} is on the new branch {branch}");
            (runner::switch_or_create(dir, branch), said)
        }
        "pull" => (runner::pull(dir, Pull::FastForward), format!("Pulled {on}")),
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
            (runner::push(dir, None, false), format!("Pushed {on}"))
        }
        _ => return Reply::error(400, "Bad request"),
    };
    if let Err(why) = ran {
        return refused(failed(why));
    }
    // A push changes nothing the commands run.
    let restart = match what {
        "push" => Vec::new(),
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
        let status = || git::status(dir).unwrap();
        let why = |b: &str| switch_refusal(dir, "api", &status(), b);
        assert_eq!(why("main").as_deref(), Some("api is on main already"));
        assert_eq!(why("nope").as_deref(), Some("api has no branch nope"));
        assert_eq!(why("other"), None);
        // A change the switch would lose.
        std::fs::write(dir.join("a"), "3").unwrap();
        assert_eq!(
            why("other").as_deref(),
            Some("a differs on other: commit or stash in a gerdr window first")
        );
        std::fs::write(dir.join("a"), "1").unwrap();
        // Out in another worktree.
        let wt = tmp.0.join("wt");
        git(
            dir,
            &["worktree", "add", "-q", wt.to_str().unwrap(), "other"],
        );
        assert!(why("other").is_some_and(|w| w.starts_with("other is checked out in")));
        git(
            dir,
            &["worktree", "remove", "--force", wt.to_str().unwrap()],
        );
        // A new branch: a name taken, or not a name.
        assert!(create_refusal("api", &status(), "other").is_some());
        assert!(create_refusal("api", &status(), "a b").is_some());
        assert_eq!(create_refusal("api", &status(), "feat/x"), None);
    }

    #[test]
    fn files_names_three_and_counts_the_rest() {
        let all: Vec<String> = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
        assert_eq!(files(&all[..2]), "a, b");
        assert_eq!(files(&all), "a, b, c and 2 more");
    }
}
