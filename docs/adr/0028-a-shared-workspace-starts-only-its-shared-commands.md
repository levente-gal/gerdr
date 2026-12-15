# 0028: A shared workspace starts only its shared commands

Status: accepted

## Context

A workspace's commands came from two places. One was the shared project file (`.gerdr/project.toml`), which the team writes. The other was what gerdr saw running in each pane at shutdown. After a reboot gerdr ran what it had seen, so a workspace in the file could come back running commands that aren't in it, and miss ones that are. The card's restart ran saved choices without asking, so the user couldn't see what it would run.

## Decision

A workspace in the shared file starts only its **shared commands** after a reboot (`projects::reboot`):

- A shared command is a command leaf of the file's tabs for that workspace: not `zed`, `shell` or a page. A pane is linked to its leaf by `PaneRecord::shared`.
- A reboot types the file's line, as written, in the workspace's folder. It doesn't run the argv gerdr captured.
- It does so whatever ran in the pane at shutdown, unless the user said not to (`skip`, the pane's toggle-restart).
- An extra pane, one with no leaf in the file, keeps its layout and its last command, but nothing starts in it. One notice per workspace names what ran there at shutdown. Port to shared adds it to the file.
- A leaf the team takes out of the file makes its panes extra panes. Taking a change stops nothing.
- A shared command that is also a run command doesn't start in its pane: the flow daemon runs it (ADR 0025).
- A sandbox pane starts nothing, as before.

Workspaces not in the file work as before: what ran at shutdown runs again, unless it is never run again (`DENY`) or skipped.

Every pane keeps its **last command** (`PaneRecord::last`) until it closes, after the command ends and after a gerdr restart. The pane's Restart button reruns it. It is apart from what a reboot runs: in a linked pane the button reruns the last command, while a reboot and the card's restart run the file's line.

The card's restart always opens its dialog. The saved choices (`restart_choices`) only decide which rows start checked. Its list is what a reboot would run.

## Why

- One source per workspace: what the team wrote is what starts, on every machine.
- A pane's own button is the user's, for what they ran last there: the tests they ran an hour ago, say.
- A dialog every time costs one Enter and never runs something unseen.

## Consequences

- A shared command the user stopped comes back after a reboot. To keep it stopped, they skip it in the pane.
- "Choose commands to restart…" left the workspace's menu: the restart always asks.
