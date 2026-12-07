# 0014: The flow daemon runs the flow

Partly replaced by ADR 0015: plain edits are commands too, not `edit(slug, |f| …)`.

## Context

ADR 0013 made the flow daemon (`gerdr --flow`) the one writer of feature records, but the flow still ran in every gerdr: each watched the stage agents, started the next stage and saved after it had acted. Two gerdrs showing one feature both drove it. Each started an agent before its save was refused, so one press could start two agents, and with every gerdr quit nothing went on at all. Letting only one gerdr drive a feature was ruled out: who drives moves when gerdrs come and go, and the flow would still stop with the last one.

## Decision

The flow runs in the flow daemon, in one `flow::Engine`, for every project in the project list, whether or not a gerdr shows it.

- A gerdr asks the flow to act with a command (`Request::Command`: project, slug and what to do, `flow::Act`). The daemon answers `Done`, with the pane the agent runs in if it started one, or `Refused` with why. Only the gerdr that asked focuses the pane or shows the warning. No answer: "Flow not running", as for a save.
- Start and Approve carry what the user picked on the page. Everything else the engine reads from the project settings on disk, fresh for each command.
- The engine makes the agents' panes itself, in the project's herdr session, which it starts only when it must start an agent. It saves the pane in the record, and each gerdr takes the pane in from herdr's events, as it takes in any pane it didn't make.
- The engine watches the agents itself: its own poll of each session's agents, its own `Watch` per run. After a restart it builds them again from the records and the panes there; their timers start over.
- The engine types into an agent only while the agent is at rest and its input line is empty. Typing into a chat stays a gerdr's.
- What happened (a stage ready, an agent blocked) is news: it goes to the gerdrs subscribed to the project, and with none, the daemon shows the system notification itself.
- A gerdr's snapshot of a feature is its record and the live state the engine keeps beside it (starting, checks, stopping, logs, agent states). A gerdr keeps no flow state of its own.
- A plain edit (a title, a pick) is a function on the record, `edit(slug, |f| …)`: on Stale it is applied to the daemon's record and put again, once.
- The flow moves in steps (stage agents, fix rounds and checks, setup and Ship, retro and starting, other machines); the old code goes with each step, with no switch back.

## Why

- One engine starts each agent once: there is no second gerdr to start another.
- The flow goes on with every gerdr quit: a stage ready starts the next, and the user is told. Quitting asks whether to stop the daemon too (the quit dialog's Flow daemon row). With no gerdr, the daemon runs a project's flow only while its session runs, so a project stopped or forgotten isn't started again; what it tells the user, and what only a gerdr types or closes, waits for the next gerdr showing the project. It reads the settings file again when it changes.
- Commands, not whole records, for what the flow does: the daemon decides on the record as it is now, not on a copy a gerdr held.

## Consequences

- The engine runs without a display: what it needs of one (`pane_env`: the Wayland and X displays, the theme) comes from the last gerdr's `Hello`.
- The phone still reads the records from disk and asks a gerdr to act.
- The daemon is still started by gerdr; there is no system service.
- Every command waits on a socket round trip.
