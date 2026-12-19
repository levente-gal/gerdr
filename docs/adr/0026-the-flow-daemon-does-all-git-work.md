# 0026: The flow daemon does all git work

Status: proposed

## Context

The desktop's repositories panel runs git itself: a poll every 3 s (`watch_git`), auto-fetch, the reads behind its detail tabs, and every action (commit, push, pull, merge, stash, discard, branch moves), all through the git runner (ADR 0003) but from the desktop's own threads (`src/git/repos/batches/desktop.rs`). The web server runs a smaller set straight from its own process (`src/phone/repos.rs`), outside ADR 0018. The CI/PR card is read with `gh` by the desktop only (`src/github/ci.rs`), and the panel's review comments sit in a JSON file the desktop writes (`src/git/repos/review.rs`).

A web client with the desktop's git panel would make two processes poll and act on the same repositories.

## Decision

The flow daemon does all git work for every client, desktop and web.

- A client asks for git work (`git::work::Work`) on a connection of its own (`Request::Git`): a status round, a fetch, the check before a batch, a batch, a stop, the panel's diff, log and stash reads, the worktrees panel's looks, checkouts, deletes and squashes, the identity dialog's guess and save. Nothing is answered: what the work comes to is written back on that connection as it comes (`Reply::Git`, a `RepoEvent`), and the client handles it as it did its own threads' results. No client waits on a push, fetch or pull.
- The daemon runs each connection's work in a `Worker`. Actions in one repository take its turn (`runner::Turn`), now one per machine: a second client's action waits, and says what it waits for ("waiting for the pull"). Reads don't take turns.
- What runs in each repository (`runner::turns`) is written to every git connection as it changes, for the footer's tasks.
- The checks before an action (`predict_merge`, `switch_blockers`, `unmerged_commits`, …) run in the daemon as `Work::Check`; their verdicts come back and the client asks its question, then sends the batch. The web asks through the same checks as a window.
- Clients still say when to read status: the desktop's 3 s round, a web page when it is asked. The daemon holds no poll of its own, so it is idle when no client asks (ADR 0015).
- Each client keeps its own panel state: tree cursor, checked files, the commit message being typed, the open detail tab or sheet. The `Panel` model stays the client's.
- A client with no daemon gets no git: the desktop raises "Flow not running" with Restart (not while one is starting). A link lost mid-work fails what it was doing ("the flow daemon stopped") and frees the reads waiting on it. There is no direct-git fallback.
- Diff edits (`diff_edit.rs`) are file writes, not git, and stay the desktop's.
- (Superseded by ADR 0033: the daemon also says when, and keeps what was read.) The CI/PR card is read with `gh` in the daemon too (`Work::Ci`, told `RepoEvent::Ci`). The desktop still says when: its timer, every 20 s while something runs, else every 90 s, and when its repositories change. It keeps what was read, tells what finished and puts the failed reads in its own problems.
- The review comments of the repositories panel (`reviews/<project>.json`) and of worktrees' diffs (`reviews/worktrees.json`) are kept by the daemon: a client reads and keeps them with `Request::Review` (`review::Ask`), answered with the review. A review that couldn't be read isn't saved over: before the next save it is read again and the comments written since are added. The comments of a feature's own reviews were already the flow's.

## Why

- One process acting per repository means no two clients race on the same index or refs.
- The web server reaching git only through the daemon keeps ADR 0018's rule.
- One path, with no fallback, is one thing to test.

## Consequences

- `src/phone/repos.rs` loses its direct git calls; until the web's git tab (ADR 0027) it waits on its work.
- The desktop's git panel stops working while the daemon is down; it already raises the "Flow not running" problem.
- New requests and acts raise `PROTOCOL`.
