# 0015: No gerdr writes a record, and the flow daemon ends when idle

## Context

After ADR 0014 the flow ran in the flow daemon, but much of what changes a feature still ran in gerdr: Ship, the sandbox, starting a feature, research, pull request reviews, own agents, the stage pages. They changed gerdr's copy of the record and sent it back whole (`Put`), and on Stale applied the change again to the daemon's record. A feature on another machine moved only while a gerdr was open on both, over links each gerdr made itself. The AI work (`ai_work`) kept only what gerdr saved, so most of what the daemon did was never kept. And a daemon, once started, ran until it was told to quit.

## Decision

A gerdr never sends a record. Every change to one is a command (`Request::Command` with a `flow::Act`), made in the daemon on the record as it is there.

- `Put` is gone, with gerdr's `save_feature` and what it kept unsaved for a daemon down. `PROTOCOL` is 3.
- Each area has its own change, answered as `Act` answers: `Ship`, `Sandbox`, `Research`, `Pr`, `Manual`, `PlanReview`, `Review`, `Create`, `OwnAgent` and the others. The small edits a page or panel makes (a line logged, a check's card dismissed, a stage's tab gone, a repository touched, a base set, a feature's own checks) are `Act::Record` (`features::record_change`).
- What a change runs off the thread (a setup, the checks, a hand back) runs in the daemon, and comes back to it.
- The daemon keeps the AI work: it starts its own `ai_work::Live`, takes each record as it is when it first holds it, and keeps what changes at each save. gerdr's own still keeps what it backfills and rescans when asked.
- Other machines are the daemon's: it makes the links, and it talks to the daemon there, started if none answers (`machines::flow_link`). A feature moves between two machines with no gerdr open on either. A gerdr uses its daemon's links and makes none, but for the links the machine dialogs try.
- The daemon holds the lock of each project's features (`<data>/features/<project>.lock`) while it lives.
- The daemon ends once it has had nothing to do for 10 minutes: no root of its own, no open feature it holds, no link to another machine up, and no connection open, from a gerdr or another machine's daemon. A gerdr or another machine starts it again when they need it.

## Why

- Commands, not records: each change is made on the record as it is now, so there is no Stale and nothing to apply again.
- Daemon to daemon: no desktop is needed on a remote machine to take a feature from it, hand one back, or stop its sandbox.
- Ending when idle: a daemon nothing needs costs memory and keeps old code running after an update; anything that needs it starts it again.

## Consequences

- This replaces ADR 0013's "it keeps running after that gerdr quits", its `Put`, and ADR 0014's `edit(slug, |f| …)` for plain edits.
- A new edit of a record from gerdr needs a change in its area's enum, or in `RecordChange`.
- A gerdr refreshes what shows a record (its panel, the open diff, the Plan review suggestions) when the daemon sends it on, not when it saves.
- A sandbox on another machine can be restarted only with a gerdr open there; stopping it needs none. (Replaced by ADR 0016: the daemon starts it.)
- A link a machine dialog tries is gerdr's own, and a kept one stays so until gerdr starts again.
- The AI work's errors in the daemon go to its log, not to gerdr's problems. The tasks panel no longer lists the AI work the daemon brings from another machine.
