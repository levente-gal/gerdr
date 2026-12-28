# 0025: The flow daemon runs a project's run commands

Status: accepted. Where the commands run: replaced by ADR 0029, each in its own pane. Stopping a project: ADR 0043, by the daemon for a window too.

## Context

A browser is to start a project from its repositories' main worktrees, show what it prints, and stop it, with no window open. The commands are known (`workflow.run`, what a sandbox runs), but only a sandbox ran them.

## Decision

The flow daemon runs them (`projects::run_commands`), asked by `Request::RunCommands`.

- Each runs in a pane of its own, in a herdr workspace labelled "Run" of the project's session, in its repository's main worktree.
- It runs through a small script in `~/.local/state/gerdr/runs/<project>/`, which keeps its process id and, once it ends, its exit code. Whether a command runs is read from those.
- `book.json` beside them says which pane each was started in. Only the daemon writes it.
- The start commands run first whenever none of the project's run commands runs. If they fail, nothing is started.
- Stop presses Ctrl+C in the pane. Stopping the project does that, waits up to 5 s, stops the herdr session, then runs the stop commands.
- An end the user didn't ask for is told once. Nothing is started again on its own, not after a reboot either.
- A command the daemon didn't start, found running in its repository's main worktree (a process there whose arguments end with its words), shows as running in a terminal. Start leaves it be, and the browser neither stops it nor shows its output.
- A browser reads only panes of that workspace, and types nothing to them.
- A window shows the workspace, keeps no record of it and runs nothing in it again.

### The window asks the daemon too (2026-12-15)

The daemon is the only thing that starts, stops and restarts run commands. A window asks it with `Request::RunCommands`, as a browser does, so both see and control the same commands.

- A window opening a project whose session doesn't run runs the start commands itself (after the trust question, which now also covers run commands). It then asks `Start { hook: false }`, so they don't run twice. If the start commands fail, nothing is started. The daemon starts what doesn't run yet, so opening a project a browser started starts nothing.
- A browser's Start still runs the start commands itself (`hook` defaults to true).
- A window restoring its terminals doesn't run a run command again: a terminal whose saved command is one, in its repository's main worktree, comes back as a shell, and a notice says so.
- Prefix S and Prefix A in a console of the Run workspace stop and restart its command through the daemon. The run prompt lists the project's run commands with how each stands, and has rows to start or stop them all. "Run now" on a run command's row in the settings starts it through the daemon.
- Stopping a project from a window has the daemon stop the run commands first (Ctrl+C, up to 5 s), then stops the session as before. (Amended by ADR 0043: the daemon does all of it.)
- Closing the Run workspace asks "Stop N run commands?". The daemon stops them, then the consoles close. Closing one console (`Closing { pane }`) counts as stopping its command: its end is not told.

## Why

- Panes, not child processes: what runs outlives the daemon, shows in a window, and gets the shell's Node and venv as any terminal does.
- A script, as herdr gives no exit code, and Ctrl+C makes a shell drop the rest of a typed line, so a line can't write its own.

## Consequences

- The daemon doesn't end while a command runs.
- A session the daemon started runs already when a window opens the project, so the window doesn't run its start commands, nor what ran in its terminals, again.
- A run command typed by hand in a window's terminal is not the daemon's: both sides show it as running in a terminal, with no controls.
- The workspace is known by its label, as herdr keeps no metadata of it after a restart.
- `PROTOCOL` went to 14, then to 22 for `Start { hook }` and `Closing`.
