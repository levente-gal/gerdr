# 0003: Every git goes through the git runner

## Context

gerdr ran git through five runners of its own: `git_ops::exec` (the repositories panel), `git::git_run` (worktrees), `feature::layout::git` with `git_bytes` and `git_within` (features, Ship), `pr_post::run_git` (posting a review) and `project_run::git` (project runs). Each had its own time limit or none, its own env, and its own line on why a command failed.

Fixes landed in one and not the others. The panel names the hook that refused a push and gives writers ten minutes; the others don't. The 2026-11-12 sweep moved every git onto `git::command`, and a later commit (f448ecd6) added a raw `Command::new("git")` again. `pr_post` force-pushed and moved a ref with no turn, so it could race a panel fetch.

## Decision

Every git command gerdr runs goes through the git runner in `git_ops`:

- `read(dir, args) -> Option<String>`: asks, silent on failure, no turn;
- `run(dir, args, Reach) -> Result<String, Failed>`;
- `run_bytes(dir, args, Reach, input) -> Result<Vec<u8>, Failed>`.

The caller names the command's reach (`Read`, `Local`, `Network`); it is never guessed from the subcommand. The reach sets the time limit and the env. A command that runs past its limit is killed with its process group.

A command that isn't a read takes its repository's turn (`Turn`, keyed by `common_dir`), waiting for it unless the thread is stopped. A thread that holds the turn already runs on in it. Callers still take a turn around an operation of several commands, so it keeps its own label ("the squash").

A failure is one type, `Failed`: its kind, one line on why (a remote's refusal, the hook that refused it, hints cut) and the commands run.

A test fails on `Command::new("git")` or `git::command(` outside `git.rs` and `git_ops.rs`, test code aside, with a list of the places allowed for now.

## Why

- Locality: a fix to limits, env or messages lands once and reaches every caller.
- No write races another: the turn is taken where the command runs, not left to each caller to remember.
- One fixture tests the runner; the copies' tests of their own wording go.

## Consequences

- Feature commands that had no time limit get one: 60 s for a read, 10 minutes for a local write, 2 minutes for the network.
- A feature's write may wait for a panel batch in the same repository, and the reverse.
- The places on the allow-list (`pr_post`, `machine_repos`, `launch`, `feature/sandbox_run`, `feature/remote`, `feature/lease`, `feature/hook` and others that build their own command) are reviewed one by one later; a new one needs a reason in the list.
