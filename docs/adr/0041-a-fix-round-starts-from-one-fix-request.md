# 0041: A fix round starts from one fix request

Status: accepted. Corrects ADR 0020 on the outdated mark.

## Context

Six places in the daemon started a fix round, and the desktop started a seventh for Code review. Each did the same steps with commands of its own: write what to fix, open the round, back up the comments, note what dropping the round gives back, mark or delete the source, tell the agent. The order was known by convention only, and it differed:

- Comments were backed up after the round opened. A failed backup left a round running whose drop couldn't bring them back.
- A shipped feature opened again before the user had said which agent takes the fixes; Esc then left it open with no round.
- The desktop's Code review and the web's sent different text and closed different things.
- The user's pick of an agent was kept in the daemon between two commands, and could outlive a start that was refused.

## Decision

- A stage makes a **fix request** (`FixRequest`: who asks, what, the text, gerdr's plan if there is one, what the round takes) and calls `Engine::start_fixes`. It is the only way a round starts. `flow/stages/fix_request.rs` holds the order; its steps are private.
- The order: refuse; ask which agent; back up; write the files; open the round with what it took and gives back, in one save; delete the comments; tell the agent. Up to the save nothing in the record changed. A start refused or asked changes nothing.
- What a round takes is `Takes`, one variant per source, beside what it gives back (`GiveBack`), so a new source has to say both.
- Comments that can't be backed up stay, and the round doesn't start. It says why.
- The agent picked goes inside the start command (`fresh`). The daemon keeps no pick, and the fix switch changes only once the round starts.
- A desktop sends `Act::CodeReviewFixes`, as the web does. Eight commands that did parts of a start are gone (`PROTOCOL` 28).
- When a round took findings or comments, every desktop hears it (`Effect::FixesStarted`): the feature's diff closes and Code review's page goes to its fixes. Where a comment is being written both stay.
- The text sent to the agent marks no comment outdated. The diff on screen still does.

## Why

- The bugs above were bugs of order between callers. One call has one order.
- The agent reads the code as it is, so "the code changed since" told it nothing it won't see. Only a desktop could work it out.

## Consequences

- A test starts each kind through its command and drops it again: the record must read as before.
- A web page's fix switch no longer keeps the next start from asking which agent takes it.
- A desktop's comment that couldn't be saved stops the send.
