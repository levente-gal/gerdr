# 0012: A pull request's review trusts its CI: no Verify, and failed checks refuse it

Status: accepted. Amended by ADR 0031: code changed here goes through Verify here, where fixes are made here.

## Context

A pull request's review went through Verify first (`pr::STAGES`). At the head reviewed, GitHub's checks stood in for gerdr's own; once code changed here, the project's checks ran locally. That doubled what CI already does, needed the pull request's code set up to run here, and held a review at Verify while it waited. A pull request whose CI failed could still be picked, reviewed and approved.

## Decision

GitHub's CI is a pull request's Verify.

- `pr::STAGES` is AI review, Code review, Manual test, Ship. Verify is marked when the review is made, by "pull request", on the code's patch like Build. Code changing sends it back to AI review at most (`Feature::invalidate`).
- Record format 6 marks Verify on reviews from before; what they kept of Verify stays on disk, unseen.
- A pull request whose checks failed isn't reviewed. The checks read are those its repository requires, or all of them when it requires none (`pr::required_ci`, `gh pr checks --required`). Running or unknown checks don't refuse; a gh that can't read them doesn't either, and is logged.
  - The review dialog shows each pull request's CI mark and refuses a pick holding one that failed, on its error line. A pull request the review already holds isn't refused.
  - Making the review, adding pull requests to it, updating it to a new head and reopening its Ship read the checks again, off the thread, and refuse the same way.
  - Approve is refused while they fail; Comment and Request changes always go.
- The card's Verify dot goes red and its line starts "CI failed" while GitHub's checks fail; Ship's page lists them.
- A review takes no base in: GitHub has the author update their branch.
- Someone else's pull request gets no fix round unless fixing it here is on (Alt+W).

## Why

- CI already ran the checks on exactly the head reviewed; running them here again costs setup and time and proves nothing more.
- Reviewing code that fails its CI wastes the review: the author changes it anyway.
- Required checks are what the repository says gate a merge; an optional one failing doesn't.

## Consequences

- Fixes made here aren't checked here: they're checked once pushed, by CI on the new head.
- The card and Ship's page count every check, not only the required ones (the watch reads the rollup); the gates read the required ones. They can disagree when an optional check fails.
- A gh outage lets a review through: the gates never block on what they can't read.
