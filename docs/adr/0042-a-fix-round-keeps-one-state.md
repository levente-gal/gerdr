# 0042: A fix round keeps one state

Status: accepted. Follows ADR 0004, for a fix round.

## Context

A fix round (`feature::fix_round::FixRound`) kept where it stood in four fields: `phase`, `ready`, `stalled` and `asking`. About 15 places in the flow wrote them by hand, each clearing the ones it knew of. The type allowed sets of them that mean nothing, and two happened:

- The agent's tab closed while the user was asked who makes the next group. The round was asking and stopped at once, so the ask's countdown never ran out and the round hung.
- "Stopped since" had no field. The sidebar and the inbox showed when the plan was written.

Two phases, `compacting` and `compacting-to-fix`, were left from before each round got a fresh agent.

## Decision

A fix round keeps one state, in `feature/fix_round/state.rs`:

- `Planning`: its agent writes the plan. It may be stalled, and says why.
- `Ready`: its plan waits for the user, since when.
- `Fixing`: its agent is at work, or the user is asked who makes the next group, or it stopped with fixes left (why, and since when).

The state is private. The rest of gerdr reads it by name (`phase`, `stalled`, `asking`, `ready_since`, `stopped_at`, `written`). Only the transitions there change it (`plan_asked`, `plan_ready`, `fixes_sent`, `group_asked`, `stop`, `over`, …). As in ADR 0004, each names the states it goes from. Asked in any other it changes nothing, warns and returns false, and a `debug_assert` catches it in tests.

The flow tells the agent first, then makes one transition, then saves once. A transition talks to no agent, writes no log and saves nothing.

When the agent's tab closes during the ask, the ask stays and its countdown goes on. A fresh agent makes the group, whatever the answer. An ask put off waits. An agent that says it is blocked takes the ask away: the round stops.

The compact phases are gone.

## Why

- One value can't be asking and stopped.
- The field is private, so no test has to search the source for writes of it.
- The transitions are tested in one place, with no agent and no files.

## Consequences

- The feature record goes to version 7. `Feature::migrate` works each round's state out once from its old fields. A round found asking and stopped is asking again. One found compacting is stalled or stopped, and the user asks for it again. Stopped rounds count from when their fixes went. Older gerdrs can't read version 7 records: every install updates together.
- A round sent again starts its groups' numbers anew and unticks its fixes. It remembers which were ticked, and dropping it ticks them again, on the page of the stage that asked too.
- What a round leaves behind (`Trail`), with its token and commit readings, is still written where it is read.
- Recorded ai_work events keep their old shape. They are history.
