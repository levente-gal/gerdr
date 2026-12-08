# 0016: A client holds only a flow view, and the daemon runs the whole flow

## Context

After ADR 0015 no gerdr wrote a record, but each still held a whole flow engine, the same type the flow daemon runs. Its saves were dropped with a warning, so "only the daemon writes" held by a log line, not by the compiler, and changes made in a gerdr's engine were lost: a retro freed after an abandon, a sandbox's setup on another machine, a Verify of checks on another machine. Ship's git work, starting a feature and starting a sandbox still ran in a gerdr, so a feature could not go from start to Ship with no gerdr open. Queries read "the daemon's jobs, or else the mirror", and some read the gerdr's own herdr panes or machine links, which a client with no herdr (a web client) does not have.

## Decision

A client (a gerdr, later a web client) holds only a **flow view** (`flow::View`): the records, the mirror and the flow settings, as the daemon sends them. It reads it, and changes the flow only by commands. The compiler enforces it: the view has no `save_feature`, no `feature_mut`, no jobs.

- The daemon's engine holds a flow view too. The mirror is the published part of its run state, kept current where that changes, not rebuilt from jobs; the engine keeps only its private details (threads, watch internals) in `jobs`. Each query is written once, over the view.
- The daemon sends how herdr's panes stand in the mirror: each project's session as it saw it, and other machines' panes as its links list them. An agent's state, a stage's standing and whose turn it is are worked out over the view, the same for every client.
- Machine links are the daemon's alone. Placing a stage, and the sandbox and hand-back refusals, are decided in commands (`Refused` with why); what a page shows of another machine comes in the mirror.
- The daemon runs the whole flow from start to Ship: starting a feature, Ship's git work, and starting sandboxes, here and on other machines. The features being started come in the mirror.
- What only a gerdr's window uses (tails, the machine dialog, sandbox pages, what was asked to take, what is shown) is that gerdr's own state, not the view's.
- A command's `Done` no longer carries a pane: a client learns of a new pane from the records.
- A gerdr still reads what a question needs before it asks (what removing worktrees loses, what a sandbox needs here, who can push to a pull request) and files proposals on the team's tracker; what follows the answer is a command.

The split is made wall first: a gerdr's engine becomes a view, and what then fails to build is moved, one area per commit.

## Why

- A rule the compiler keeps cannot be broken by a new call; a dropped save is only a log line.
- One query over one view gives every client what the daemon's own queries see.
- A web client has no herdr and no links: everything it shows must come from the daemon.

## Consequences

- This replaces ADR 0015's "a sandbox on another machine can be restarted only with a gerdr open there".
- The engine's effects still carry gerdr's UI pieces (`MenuAction`, `confirm::Then`), and gerdr still writes the project file; both move with the web client.
- The branch merges only once the merge-bar probes pass again, a feature goes from start to Ship (Manual test and sandbox included) over the socket with no gerdr running and a gerdr opened afterwards shows it all, and the build has been in daily use for a week.
