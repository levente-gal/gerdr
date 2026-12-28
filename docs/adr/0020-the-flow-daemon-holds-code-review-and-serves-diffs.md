# 0020: The flow daemon holds Code review's comments and serves a feature's diff

Status: accepted

## Context

A desktop's Code review held the user's comments on the code in its open review and wrote them to the feature's folder (`code-review-comments.json`) itself; sending them to fix started there too. The viewed ticks were already in the record, set by command (`Act::Viewed`). A browser could neither comment on the code nor send the comments to fix, and had no diff to look at: the web server has no git work of its own (ADR 0003, ADR 0018), and Approve's gate was worked out from the desktop's open review alone.

## Decision

The flow daemon is the one writer of Code review's comments, as it is of a file's line comments (ADR 0019), and it reads a feature's diff for a browser.

- Comments change by command (`Act::CodeComment`), with the change ADR 0019's line comments take (`DocCommentChange`): a desktop sends each change of the user's as its own command, a browser its own; an edit or delete names what it saw, and one changed since is refused. A comment is added only as `Insert`, quoting the diff's lines it is on, as a desktop's review quotes them and as `DiffOf` gives them to a browser. After each change every desktop's review of the feature takes the daemon's comments in (`Effect::CodeComments`), its tab's too while another tab shows, unless one is being written there; a review coming back to show takes in what changed meanwhile, and an open one ticks the files the record has viewed.
- Sending them to fix is a command too (`Act::CodeReviewFixes`): the daemon writes the text from the comments, starts the round planned or unplanned, keeps them for the round and deletes them. A fix round's agent picked on an ask starts it again by that command, on every client.
- `Request::DiffOf { project, slug, repo, file }` answers a feature's diff, read then through the git runner: its files per repository, each's viewed tick and committed blob, its counts, and the gate Approve asks; of one file, its hunks with old and new line numbers, each line coloured as the desktop colours code, and the comments and findings placed on their lines. The user's own findings on no file come with the general comments, named as a desktop names them. A binary file is listed, not shown; a file past 3000 lines is listed with its size. It is read off the daemon's lock.
- Approve's gate is one function (`FeatureOf::gate`) of the viewed ticks, the comments, the findings and the diff as read. A desktop asks it of its open review; the web server, of the daemon's read (`DiffPage::refusal`). Each hands what it says to the press plan (`Sees::review_held`), which decides Approve on both, as it does Plan fixes and Make fixes. The daemon doesn't ask it again: that would read the whole diff twice.
- Once Code review is done, or the feature closed, its comments and viewed ticks no longer change: the daemon refuses them (`code_locked`), by the rule a desktop's diff and a browser's page show (`FeatureOf::locked`). In a fix round, comments are taken again.
- A browser's page has the buttons of a desktop's diff (`FeatureOf::buttons`, sent in `DiffPage`).

## Why

- One writer: a comment made in a browser isn't lost to a desktop's save of its whole list, and both show the same.
- The diff is the daemon's to read, as every git read of the flow is: the web server stays a view client.
- One gate means a browser can't approve what a desktop would refuse.

## Consequences

- Each change of a comment on the desktop takes a socket round trip.
- A desktop's edit of a comment a browser changed first is refused, and its review shows the daemon's comments again, the desktop's words kept as a comment of their own (as ADR 0019's).
- The text fixes send marks no comment outdated, from a browser or a desktop (ADR 0041); a desktop's diff still shows which are.
- A big diff is read whole for each `DiffOf`, a file's hunks only sent.
- `PROTOCOL` went to 8 (`CodeComment`, `CodeReviewFixes`, `CodeComments`, `DiffOf`).
- `PROTOCOL` went to 9 (`DiffOf` lists the general findings).
- `PROTOCOL` went to 29 (`DiffOf` sends the page's buttons, and why it is locked).
- A comment refused keeps its words: a desktop's stays in its review, sent once it is reopened; a browser's box comes back with them.
