# 0032: A review ships its own repositories like a feature

Status: accepted. Refines ADR 0012: a review's pull requests still take no base in, and its Ship still submits the review.

## Context

A review can take in a repository that no pull request under review is in. Example: the user takes over the fixes of #516 and changes aft-backend too. Ship's page of a review showed only its pull requests. The normal ship check was off for every review (`ship::probe`), so that repository's commits had no way to GitHub. It also held the review back: `on_head` asked every repository to sit on a pull request's head, so Comment and Approve were refused for good.

## Decision

Ship goes by repository, not by the feature's kind.

- An **own repository** is a touched repository with no pull request behind it (`Feature::own_repos`). For a feature, that is every touched repository.
- A review with own repositories gets the normal Ship check over them only. Its page shows the review first, then "Your changes": the check, the cards and the routes, as a feature's Ship page has them. Base update and conflict resolving work on own repositories only.
- An own repository goes to origin under the first pull request's head branch (`Feature::push_branch`). The local branch keeps its name. The first push stops when origin has that branch already.
- Its pull request is titled as the first pull request under review. Its body is the summary, then "Goes with" links to the pull requests under review. It is kept in `shipping.prs`, not in the review's pull requests, and gerdr posts no comment linking it.
- In a review, the summary agent describes the own repositories only. It reads the pull requests under review as context. A review with no own repository asks for no summary.
- Enter on a review's Ship page: Ship while a step ticked is left (see "Ship runs everything" below), then post the review, finish.
- Shipping never marks a review's Ship done. Only Finish does. Finish asks first when an own repository has commits not shipped.
- The review keeps Ctrl+Enter, Ctrl+Shift+Enter and Ctrl+E. The own repositories' Fix CI, Plan fix and Edit summary are Ctrl+Alt+Enter, Ctrl+Alt+Shift+Enter and Ctrl+Alt+E. Ship's other keys act on the own repositories.

## Ship runs everything (2026-12-18)

Pressing Push for the pull requests' fixes, then Ship… for the own repositories, read as two ways out of one page. Now Ship is the only way.

- Ship's page of a review has "Pull requests" over "Your changes". Each pull request under review has two ticks, kept with its repository in `ShipPlan` (`ShipStep::PushPr`, `ShipStep::MergePr`):
  - "Push the fixes of #N to its branch": ticked unless unticked, shown while commits here are not on its branch.
  - "Merge #N into its base on GitHub": unticked unless ticked, shown while it is open. It doesn't need the push.
- Ship runs, in order: the pushes to the pull requests' branches, the own repositories' steps, then the merges. It asks first and names each step ("Merge #516 into dev on GitHub").
- A merge takes the repository's first allowed way: squash, then a merge commit, then rebase. It is pinned to the head pushed or reviewed (`--match-head-commit`). gerdr never passes `--auto`, `--admin` or `--delete-branch`: the branch is its author's, the rules the repository's.
- What stops a merge stops the whole run before anything goes: it moved on GitHub, it is a draft, it conflicts, a check failed (unless fixes go to it first), changes were requested, or an approving review is required. A branch moved on GitHub or uncommitted changes stop its push the same way.
- GitHub holding a merge for its checks (they still run, or start on the head just pushed) stops nothing. The rest runs, the toast says it waits, the tick stays, and Ship stays the page's primary. The next Ship merges it.
- A push to a pull request's branch and a merge of it have no Undo. They are in the ship log.
- Finish is offered, and Finish… pressed goes on, only once no step ticked is left: the user unticks what can't run now.
- The Push buttons and `Ctrl+Alt+S` (Ship…) are gone: Enter is Ship.

## Why

- The rule is per repository, so one review can hold both kinds of repository, and nothing is special to one feature.
- One branch name across the review's repositories reads as one change on GitHub.
- The review is the user's word on someone else's code, so finishing it stays a step the user takes. Their own pull request can stay open after it.

## Consequences

- `on_head` and the uncommitted-changes check look only at the repositories a pull request is in.
- A review's card and Ship line add how its own pull requests stand (`own_pr_words`).
