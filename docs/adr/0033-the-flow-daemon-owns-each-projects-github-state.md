# 0033: The flow daemon owns each project's GitHub state

Status: accepted. Supersedes ADR 0026's line on the CI/PR card ("the desktop still says when … it keeps what was read").

## Context

The desktop and the web each read the CI card with `gh` on their own timers (`CiWatch`, every 20 s or 90 s; `phone/shell_git.rs`, a thread per project). Each kept its own copy, so two clients showed different CI for the same repository and ran the same `gh` calls twice. The daemon read three more things on timers of its own: a feature's pull requests and the CI of bases it pushed (`PRS_EVERY`), and the pull requests under review (`refresh_pr_reviews`). The desktop read the inbox's issues on a thread, and the review dialog and the web read open pull requests when asked. Nothing was read after Ship pushed: the card and the inbox waited for their next round. Nothing backed off when GitHub's rate limit ran out.

## Decision

The flow daemon owns one **GitHub state** per project (`github::state::GithubState`). It holds everything gerdr shows of GitHub for the project:
- the CI card of each repository,
- each feature's pull requests and the CI of the bases it pushed,
- the open pull requests of each repository, read only while a review dialog or the web New tab asks for them (in the last 5 minutes), as listing them with their checks is costly; otherwise the state keeps the last read,
- the inbox's issues,
- a problem per repository.

Clients never call `gh` to read it.

- A **GitHub round** reads a project's state. It reads each GitHub repository (`owner/name`) once, even when several roots or projects share it. The pull requests under review are read in the same round, and their `PullRef::remote` is still kept in the record when it changes.
- Rounds run every 60 s, with no faster pace while CI runs. They run for every **shown project** (a project a client says it shows, `Request::Showing`: the one each window shows, the ones with an open web page), and for a project no client shows while its CI runs. That one drops out once everything settles, or after 2 h with nothing changing.
- A round also starts at once, after a 2 s gather:
  - when gerdr writes to GitHub (`gh` writes, all through `github::state::touched`),
  - when gerdr's git work that talks to a remote ends,
  - when a status read sees a remote-tracking ref move (a push from a terminal or an agent, in a shown project),
  - when a client asks (`Request::RefreshGithub`: the inbox's Refresh, Check again, the review dialog, a page's pull requests).
  
  A push brings one more round 10 s later, because GitHub lists the runs a push starts a few seconds late. One round runs per project at a time, with at most one queued.
- The whole state goes to every client showing the project (`Reply::Github`) when a round changed it, or a client asked for the round. A client gets it at once when it starts showing a project, and a round runs if the state is older than 60 s. Clients take it with `View::take_github`. Nothing is kept on disk.
- The daemon tells "CI finished" once, for heads gerdr pushed and for pull requests it tracks: a toast on every desktop, and one phone push: sent by one desktop, which holds it while the user is at it, or by the daemon when no desktop is connected.
- A failed read keeps what was read before and sets the repository's problem, the same words in every client. When GitHub refuses for its rate limit, the project's rounds pause until it resets, and the state says until when.
- Actions that need what GitHub has right now (a review's required checks on a press, Ship's steps) still call `gh` themselves. What they read goes into the state too.

## Why

- One reader per project means one set of `gh` calls, and the same data in every client.
- A round right after a push shows the change without waiting for a timer.
- A project no client shows still finishes its CI notice, for the phone.

## Consequences

- `CiWatch`'s reading, `shell_git::READ`'s CI, the inbox's issue thread, `Probe::prs`/`base_ci` and the direct `open_pulls` reads go. Every surface reads `View::github`.
- `PROTOCOL` goes up: `Request::Showing`, `Request::RefreshGithub`, `Reply::Github`.
- A push made in a terminal of a project no client shows isn't seen until something else starts a round.
