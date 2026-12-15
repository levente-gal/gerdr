# 0025: The flow daemon runs a project's run commands

Status: accepted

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

## Why

- Panes, not child processes: what runs outlives the daemon, shows in a window, and gets the shell's Node and venv as any terminal does.
- A script, as herdr gives no exit code, and Ctrl+C makes a shell drop the rest of a typed line, so a line can't write its own.

## Consequences

- The daemon doesn't end while a command runs.
- A session the daemon started runs already when a window opens the project, so the window doesn't run its start commands, nor what ran in its terminals, again.
- The workspace is known by its label, as herdr keeps no metadata of it after a restart.
- `PROTOCOL` went to 14.
