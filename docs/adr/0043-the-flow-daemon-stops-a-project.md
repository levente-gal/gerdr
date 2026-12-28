# 0043: The flow daemon stops a project

Status: accepted. Amends ADR 0025 and ADR 0035: a window no longer stops a project itself.

## Context

A project was stopped in three places, each its own way:

- The flow daemon, for the web view: Ctrl+C to its run commands, up to 5 s, the herdr session, then the stop commands.
- A window's Stop project, switch, Forget and change of id: the same steps written again, half in a thread and half on the event loop.
- Quit: the herdr session at once, with no Ctrl+C first, so a run command had no time to put anything away. Stop commands that weren't trusted were skipped with only a line in the log.

Whether the start and stop commands may run was decided in four places. And only the window that stopped a project knew it was stopping. A gerdr opened meanwhile attached to a session going down, and start commands could run while the stop commands still did (`make up` next to `make down`).

## Decision

- **The flow daemon stops a project, for every client** (`Ask::StopProject`, `run_commands::Worker::stop_project`): Ctrl+C to its run commands, up to 5 s, its herdr session, the project kept as stopped, then its stop commands. A window still closes the apps the project keeps running, as only it can.
- It answers at once, and tells every client how it ended (`Reply::ProjectStopped`). The window that asked says "Stopped X"; every window says what went wrong. With no window open, the daemon sends a desktop notification and a web push.
- A stop is taken while the project's commands start: nothing more is started, and start commands under way are told to end. A second stop joins the first.
- **A lock file per project** (`<id>.stopping.lock`, beside the one that says a window shows it) is held until the stop commands end. Every gerdr and daemon sees it, and the kernel lets go of it if the daemon crashes. An opening of the project waits for it, then opens it anew. A gerdr started without naming a project shows the welcome screen.
- **Quit** hands the stop to the daemon and closes. When the daemon can't be had, not even started, nothing is stopped and gerdr stays open, with the quit dialog to leave the project running instead.
- **A daemon told to quit while it stops a project** (the quit dialog's "Flow daemon", or a gerdr of another build) lets go of everything else at once: its socket, the lock of the one daemon there is, its subscribers and its links. It finishes the stop, then ends. Another daemon may run meanwhile.
- **`projects::hooks::ready`** decides whether a project's start or stop commands may run: it has none, its settings file doesn't read, they aren't trusted, or go. The window's start and the daemon's start and stop all ask it.
- Untrusted stop commands never ask on quit or switch: they are skipped, and that is said.

## Why

- One sequence is fixed once. The missing Ctrl+C on quit was a bug of a copy.
- The daemon outlives the window, so a quit doesn't wait for stop commands that may take 2 minutes.
- A lock, not a message: a daemon that finishes a stop after it was told to quit talks to no client.

## Consequences

- Stop commands run with the daemon's environment, not the window's, as they did already for a stop from the web view.
- Forget and a change of id wait for the stop commands too. When those fail, they go on and the failure is said. When the window is closed meanwhile, the project ends up stopped, not forgotten or changed.
- Without a daemon a project can't be stopped, as its features can't be saved.
- `PROTOCOL` went to 30.
