# 0031: A pull request's review verifies code changed here

Status: accepted. Amends ADR 0012: its CI gate, its no-base-update and its "no Verify before the first AI review" stay.

## Context

ADR 0012 made a pull request's CI its Verify. That holds for the head CI ran on. When gerdr makes fixes on a review (the user's own pull request, or someone else's with fixing here on, Alt+W), the code under review is no longer that head. A fix round from AI review or Code review sent the review back to AI review without running any check. CI saw the fixes only once they were pushed, after the review had passed them. Manual test's fixes did go through Verify, but only by accident: `current()` walked every stage, so Verify ran though it wasn't one of the review's stages.

## Decision

Code changed here is verified here, as a feature's is.

- `pr::STAGES` is Verify, AI review, Code review, Manual test, Ship. Verify is still marked by "pull request" when the review is made, so the first AI review starts at once (`pr::REVIEW_FROM`).
- A review whose fixes are made here (every pull request works here: `!posts_review()`) goes back to Verify when its code changes: a fix round from AI review or Code review, or a commit by hand (`Feature::invalidate`). Its checks run once no agent fixes it (`due_checks_read`). With none set, Verify passes at once. Then AI review starts on the new code.
- Manual test's fixes keep the marks while the user tries them. Passing Manual test then goes back to Verify, as for a feature (`back_to_verify`).
- Failed checks get a fix round to the Build agent, as for a feature.
- A review whose fixes aren't made here (someone else's pull request, Alt+W off, in any of its repositories) has no Verify here. Its CI's mark holds, and changed code goes back to AI review, as before. gerdr never runs their code unasked.
- GitHub moving the head (Update to new head) marks Verify by "pull request" again, on the new code (`Feature::head_moved`). Pushing fixes changes no mark.
- Verify's dot and page: while Verify is its CI's, the dot goes red as GitHub's checks fail and the page shows them first. Once it was verified here, the dot is the checks run here, and the page shows them above GitHub's. The card's "CI failed" prefix stays.

## Why

- A fix is code nobody ran yet. The review should not pass what its own checks would fail, only to find out from CI after pushing.
- Not running someone else's code unasked is why the review trusts CI in the first place. Alt+W is that ask.

## Consequences

- A review fixed here costs a setup and a check run per round of fixes, as a feature does.
- Reviews made before this keep their marks. Their next change made here goes through Verify.
- Verify of a review whose fixes aren't made here is locked as its CI's (`Feature::authors`).
