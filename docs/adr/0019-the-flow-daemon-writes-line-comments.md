# 0019: The flow daemon writes the line comments on a feature's files

Status: accepted

## Context

A desktop held the line comments on a feature's file under review (the brief, a plan, the fix plan) in its review tab, and wrote them to the feature's folder (`<stage>-comments.json`) after each change. The flow daemon deleted them once the file was approved or sent back. The web view reads that file for Send back, but could not add a comment: a second writer would be overwritten by the desktop's next save, and the desktop never read the file again while its tab was open.

## Decision

The flow daemon is the one writer of a feature file's line comments, as it is of the records (ADR 0013).

- A browser changes them by command (`Act::DocComment`): add a comment on lines of the file as it is now (the daemon quotes them as a desktop's review does), edit or delete one by its place, if it still says what the browser saw.
- A desktop's review sends its comments whole with the same command (`Put`) where it wrote the file, and takes the file's comments into its open tab when it reads the file again and has none being written.
- The comments of no feature (a chat's plan, a project run's proposals) stay a desktop's own.

## Why

- One writer: a comment made in a browser isn't lost to a desktop's save of its own copy, and both show the same.
- A browser's change names what it saw, so one made meanwhile elsewhere is refused, not overwritten.

## Consequences

- A desktop's save is still its whole list: a browser's comment made between a desktop's change and its save is lost to it. Sending each desktop change as its own command would close that.
- Line comments on a file take a socket round trip per change on the desktop.
- Code review's comments are still the desktop's (ADR 0018).
