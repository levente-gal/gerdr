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
- Enter on a review's Ship page: push the fixes, ship the own repositories, post the review, finish.
- Shipping never marks a review's Ship done. Only Finish does. Finish asks first when an own repository has commits not shipped.
- The review keeps Ctrl+Enter, Ctrl+Shift+Enter and Ctrl+E. The own repositories' Fix CI, Plan fix and Edit summary are Ctrl+Alt+Enter, Ctrl+Alt+Shift+Enter and Ctrl+Alt+E. Ship's other keys act on the own repositories.

## Why

- The rule is per repository, so one review can hold both kinds of repository, and nothing is special to one feature.
- One branch name across the review's repositories reads as one change on GitHub.
- The review is the user's word on someone else's code, so finishing it stays a step the user takes. Their own pull request can stay open after it.

## Consequences

- `on_head` and the uncommitted-changes check look only at the repositories a pull request is in.
- A review's card and Ship line add how its own pull requests stand (`own_pr_words`).
