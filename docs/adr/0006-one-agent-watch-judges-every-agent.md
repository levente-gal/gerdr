# 0006: One agent watch judges every agent

## Context

Three watches followed a stage agent's pane: the stage watch (`Watch`, in `features/stages/agents.rs`), the fix round's (`FixWatch`, in `features/stages/fix.rs`) and Verify's fixing agent (`Fixing`, in `features/stages/build.rs`). Each kept its own "worked", "resting since" and "gone since", and timed them by its own rules. A pane counted as gone after 10 s in the stage watch, after 5 s in research and at once in the fix watches. `REST` was defined twice. Only some ticks skipped a paused agent or one on a machine out of reach. While Build's agent made a round's fixes, the stage watch skipped it and the fix watch took it. That hand-off was written nowhere, and after the round the stage watch went on with what it had seen before. During the round's planning, both watched the same agent, and `Fixing` watched it a third time while it made the fixes.

## Decision

One agent watch, `feature::watch`, keeps what herdr showed of an agent over time.

- It is pure. The caller hands it what herdr says now (`Seen`: status and whether the pane is there) and the clock, and gets back a `Look`. File stamps stay with the caller.
- The watch is told the work it was given (`Work`: a stage's file, compact, plan the fixes, make them). New work starts it over.
- One rule set holds for every work. Working and blocked both count as at work. A pane counts as gone only after `STABLE` (10 s). `REST` is defined once. Each work's start and quiet times sit in one table (`Work::starts`, `Work::quiet`).
- Each work judges the `Look` by its own rules: `judge` for a stage's file, and `compact_next`, `plan_next` and `fixes_next` for a fix round. Their verdicts stay their own.
- A feature's Build agent has one `Watch`, keyed by feature and `Stage::Build`. While a fix round is open, only the round's work is judged. Its end drops the watch, so the stage watch starts fresh.
- An agent that is paused, or on a machine out of reach, isn't looked at, and every work waits.
- A watch of a closed feature, or of conflicts no longer taken on, is dropped.
- A shipped feature's retro agent is watched too (`Work::Retro`), keyed by feature and its run (`OwnRun::n`). `features::retro::judge` judges it, and its card, its turn, its review and the toast saying it is ready read that verdict. Its watch is dropped with its tab.

## Why

- The rules can't drift apart when they are written once.
- The hand-off is one line: new work starts the watch over.
- The timing rules are tested without a gerdr. The tests step the clock rather than sleep.

## Consequences

- A fix round's agent whose pane goes away now waits 10 s before the round says it is gone.
- Verify's fixing watch is gone. Its job (read the code once the fixing agent rests, or once it shows no work for 30 s) is done by the fix round's fixes work (`Watch::probed`). The Build card's "working" dot and the wait of Verify's checks read the same watch.
- A research agent blocked on a permission no longer counts as answered.
- There is no port with adapters. herdr is the only source of agent status, so `Seen` is a plain struct.
- Every watch is held and looked at in one place, `flow::watching::Watching` (2026-12-17). It says what each watch calls for, and the flow does it.
