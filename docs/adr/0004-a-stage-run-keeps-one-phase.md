# 0004: A stage run keeps one phase

## Context

A stage run (`feature::agents::StageRun`) kept what it waited for in five flags: `held`, `nudged`, `ready`, `stop` and `blocked`. About 45 writes in 9 files set them, each clearing the ones it knew of. Nothing stopped two from being set at once: held and ready, a milestone stop and a block. The page (`features/rows.rs`) and the press (`features/stages/agents.rs`) each read them in their own order, so a button could offer one thing and the press do another. A review on 2026-11-29 found 9 such mismatches.

## Decision

A stage run keeps one phase, `feature::run::Phase`: what it waits for.

- `Prompt`: its agent waits for the user to send the prompt.
- `Work { nudged }`: its agent works on the stage.
- `Gate { at }`: its file is in and its agent done, so the user approves or sends it back.
- `Milestone(Stop)`: a Build agent stopped after a milestone.
- `Blocked(Blocked)`: a Build agent stopped because the plan doesn't hold.

Only the transitions in `feature::run` change it (`sent`, `nudge`, `at_gate`, `milestone`, `block`, `go_on`, …). Each names the phases it goes from. A transition asked of any other phase is ignored, with a warning, and returns false. A `debug_assert` catches it in tests. A test fails on a `.phase =` outside `feature/run.rs`, test code aside.

Whether the run's agent is there is not part of the phase. It is read from the live pane lists. What a stage's button offers and what pressing it does both come from one answer, `Next`, worked out from the phase, the agent's presence, the lock and whether the agent resumes. Both get Next's inputs from one read, `View::next_in`: the agent's presence from the live pane lists, the lock from the files the latest probe found.

## Why

- One value can't hold two answers, so held-and-ready can no longer happen.
- The page and the press can't disagree when both ask `Next`.
- The transitions are tested in one place, without a gerdr.

## Consequences

- The feature record goes to version 4. `Feature::migrate` works a run's phase out once from its old flags. A prompt never sent comes first, then a block, then a milestone stop, then the gate. Older gerdrs can't read version 4 records: every install updates together.
- Recorded ai_work events keep their old shape. They are history.
- A Build agent let go on after a stop may be nudged once more, as the stop no longer keeps `nudged`.
