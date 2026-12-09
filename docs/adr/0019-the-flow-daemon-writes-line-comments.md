# 0019: The flow daemon writes the line comments on a feature's files

Status: accepted

## Context

A desktop held the line comments on a feature's file under review (the brief, a plan, the fix plan) in its review tab, and wrote them to the feature's folder (`<stage>-comments.json`) after each change. The flow daemon deleted them once the file was approved or sent back. The web view reads that file for Send back, but could not add a comment: a second writer would be overwritten by the desktop's next save, and the desktop never read the file again while its tab was open.

## Decision

The flow daemon is the one writer of a feature file's line comments, as it is of the records (ADR 0013).

- A browser changes them by command (`Act::DocComment`): add a comment on lines of the file as it is now (the daemon quotes them as a desktop's review does), edit or delete one by its place, if it still says what the browser saw.
- A desktop's review sends each change of the user's as its own command, at once: `Insert` (its comment as written, quoting the lines it shows), `Edit` and `Delete` as a browser's. A file done with (approved, sent back) is `Clear`ed. Nothing sends the comments whole.
- After each change the daemon has every desktop showing the file read it again, and the open tab takes the daemon's comments in, its flagged items (suggestions) kept, unless it has one being edited.
- The comments of no feature (a chat's plan, a project run's proposals) stay a desktop's own.
- A comment on the whole file (`OnFile`), and a file's comments cleared (`Clear`), are commands too: a browser's doc page has Comment on file and Clear review as the desktop's tab does.

## Why

- One writer: a comment made in a browser isn't lost to a desktop's save of its own copy, and both show the same.
- A browser's change names what it saw, so one made meanwhile elsewhere is refused, not overwritten.

## Consequences

- A desktop's edit or delete of a comment a browser changed or deleted first is refused ("That comment changed since"), and its tab shows the daemon's comments again, the browser's change kept: the desktop's words for an edit stay in the tab as a comment of their own, sent at its next save. With the daemon out of reach, the tab keeps its comments as they are and sends them at its next save.
- `PROTOCOL` went to 7 (`Put` gone, `Insert` and `Clear` new).
- Line comments on a file take a socket round trip per change on the desktop.
- Code review's comments took the same way later (ADR 0020).
