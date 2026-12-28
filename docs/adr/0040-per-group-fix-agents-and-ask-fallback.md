# 0040: Per-group fix agents, and asks that go on unanswered

Status: accepted. Supersedes the group ask of the fix groups plan (2026-12-18): "the next group goes to the same agent; asked when it is full, and waits for the answer".

## Context

Fix groups (2026-12-18) split a fix round into groups and gave each to the Build agent open, asking the user for a fresh agent once that agent was full. The ask waited forever. Once the user kept a full agent, its context only grew, so every later group boundary asked again, and a round left alone stopped at each one. Rounds got slower than before the split.

## Decision

- The fix switch (`Feature::fresh_fixes`) is **Agent per group** (the default) or **One agent**. Per group, each round and each fix group of it gets a fresh Build agent; one agent, the Build agent open makes them all. A record saved with no switch reads as per group, so old features with the old default (the open agent) change once.
- Between groups gerdr asks only when the other choice may be better: per group, when the agent there used less than `[fixes] keep_below` (80000); one agent, when it is full (`ask_within` of `fresh_above`). With no context read, it goes as the switch says.
- The same rule holds wherever fixes go to an agent (2026-12-28), in one place, `feature::fix_round::choice`:

  | Moment | Agent per group | One agent |
  | --- | --- | --- |
  | A round starts | fresh; asked under `same_below` (50000) | the agent there; asked when full |
  | Its plan is approved | fresh; its planner under `same_below`, unasked | the agent there; asked when full |
  | Its fixes go again (Send again, Continue, after a stop) | the round's own agent; fresh when full, unasked | the agent there; asked when full |
  | The next group | fresh; asked under `keep_below` | the agent there; asked when full |

  An agent that is gone is always replaced by a fresh one. Fixes gerdr sends on by itself, with no button pressed, are never asked about.
- Every ask of which agent makes the fixes goes on as the switch says once unanswered for `[fixes] ask_wait` seconds (120; 0 never asks). Its dialog and the round's card count down to it. Esc, or Later on the web, holds it (`Act::HoldFixGroup`): it then waits for the user.
- The group ask is the flow daemon's: `GroupAsk { at, keep, held }` is saved with the round, and the round's watch sends the group once `GroupAsk::due` has passed and the agent rests, with or without a window. A fallback that fails to send holds the ask.
- The ask at a round's start is a plain dialog answering a press (`Effect::Ask`), so its fallback (`AskUser::fallback`) is timed by the client showing it: the user is there, having just pressed. Run out, the client tells the flow the fallback's line first (`Fallback::said`, `Act::Unanswered`), so the log says no one answered.
- The keep ask is quiet: no gate, sidebar mark, inbox item or notification, as going on fresh is safe. The full ask keeps the gate (`GateKind::FixAgentFull`).
- `PROTOCOL` 26; 27 with `Act::Unanswered`.

## Why

- The user sets in advance how a round runs, as Build's milestones switch does, and the round runs without them.
- A question nobody answers costs two minutes, not the round.
- Fresh agents per group keep each context small. The plan and the build log on disk carry what a fresh agent needs.

## Consequences

- A round's card says when a group went with no answer ("(no answer)") and the activity log says who made each group and why.
- A switch flipped while an ask counts down changes what it falls back to.
- A full agent stopped partway is replaced without a question per group: the fresh one has the plan, the build log and the code to go on.
- A desktop dialog closed by the daemon's fallback goes with its ask; the web's ask goes as its page is drawn again.
