# 0029: A run command runs in its own pane

Status: accepted. Replaces ADR 0025's "Run" workspace.

## Context

ADR 0025 had the flow daemon run each run command in a console of a herdr workspace labelled "Run". The user lays out their commands themselves: the API server under Zed, the celeries on another tab, one pane each. A shared workspace (ADR 0028) gives those panes in the file. After a reboot the two clashed. Restore left the shared panes as shells, because their commands are run commands, and the daemon started all of them in "Run". The user's layout came back empty, and the commands ran in one workspace of their own.

## Decision

The flow daemon still starts, stops and restarts the run commands, for a window and a browser alike. Each runs in **its pane**: a pane of the project's own workspaces, which the command sticks to.

- Its pane is the one it ran in last, as the book (`book.json`) keeps it. herdr keeps a pane's id through moves within a workspace and through a server restart. A move that changes the id (`pane.moved`) tells the daemon (`Ask::Moved`), so the command goes with its pane wherever the user puts it.
- With none in the book, the window's record gives it:
  - in the workspace of the command's repository, the pane whose shared leaf is the command (`PaneRecord::shared`);
  - else a pane that ran its script. That pane is found by its id, else by its place.
- With none either, the command gets a new tab of its own, named by it. The tab goes in its repository's workspace, else in the project's home workspace, else in a new workspace labelled by the repository.
- When something other than a shell runs in its pane, Start doesn't start the command. It says what runs there, and never opens another pane.
- Closing its pane stops the command (no ended notice) and forgets the pane (`Closing`). The next Start makes a new tab.
- A command typed by hand doesn't make a pane its pane. It still shows as running in a terminal.
- Restore leaves a command's pane as it is, its venv included: only the daemon types there. No notice says so.
- A project made from its shared file opens a run command's leaf as a shell, pinned to the leaf. Once the workspaces are laid out, the window asks the daemon to start the commands (`runs_start_soon`). A window's cold open asks the same way, after the shared file's workspaces open.
- Prefix S, Prefix A, the pane bar's Stop and Restart, and the workspace card's restart go to the daemon for a command's pane. A Stop while the command doesn't run there stops what does, as in any pane. The card asks once for all its commands (`Restarts`), as the daemon does one thing at a time per project.
- A browser reads only a pane the book gives a command.
- The list of commands is still `workflow.run`. Sandboxes are unchanged.
- A "Run" workspace from before keeps running what runs in it. A command started again leaves it for its own pane, and once nothing runs there the daemon closes the workspace.

## Why

- The user's layout is the project's layout. A command lives where the user put it, and both a window and a browser control the same thing.
- A command's pane is the book's, kept by the daemon. The window's record only seeds it, so a browser alone, with no window, finds the same pane.
- Not starting in a busy pane keeps the layout. Another tab would grow the layout at every clash.

## Consequences

- A browser can start a stopped project: herdr brings its workspaces back, and the daemon waits up to 10 s for them before giving a command a new tab.
- A browser sees a command's pane after the command ends too, until its pane closes. That pane may then show what the user typed there.
- `PROTOCOL` went to 23 for `Moved` and `Restarts`.
