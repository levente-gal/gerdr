# 0002: ACP agents run in a host in their pane

## Context

gerdr reads an agent's chat from its transcript, hears it live through hooks, and reads menus, modes and models off its screen. Each agent's words on screen tie gerdr to one version of its CLI. The Agent Client Protocol (ACP) gives the same things as structured messages, and Cursor's CLI serves it natively (`cursor-agent acp`).

ACP allows one client per session, and it has no way to attach to a running one. A chat driven over ACP has no TUI of its own, and herdr knows nothing of it unless it is told.

The analysis is in `~/reports/gerdr-chat-acp-analysis.md` (2026-11-28).

## Decision

An ACP agent is an integration of its own, beside its TUI one: `CursorAcp` (`cursor-acp`) beside `Cursor` (`cursor-agent`). The user picks one or the other in the launcher.

Its pane runs gerdr's ACP host: the gerdr binary, run by the integration's command name (a `cursor-acp` link to `gerdr`, made by `install.sh`). The host:

- runs the agent's ACP server and holds its one session;
- writes what happens to a log of gerdr's own, `~/.local/share/gerdr/acp/<command>/<session>.jsonl`, which is the chat's transcript;
- tells gerdr what happens live (`chat::live`), as the hooks do, asks included;
- tells herdr the agent's state and how to resume it (`herdr pane report-agent`);
- takes lines typed into the pane as prompts, as the TUIs do, and draws a plain view of the chat with a status row and an input row.

The rest of gerdr doesn't change: the chat is read through `Store::Lines` and a `Parser`, lines go to it by `send_agent_line`, modes by Shift+Tab, a model by a typed `/model <id>`.

## Why

- The UI's seam stays as it is: `Caps`, items, live events, menus. Nothing in the UI knows that an agent is driven over ACP.
- herdr keeps owning the process. The sidebar, notifications, pause, the phone and herdr's restart keep working.
- The TUI stays for whoever wants it. Moving an agent is the user's choice per launch, not a migration.
- The log is gerdr's own format, so a breaking ACP version changes the host, not the parser or the chats kept.

## Consequences

- The pane shows the host's plain view, not the agent's TUI. `/btw`, the agent's own menus and its suggestion aren't there.
- An ACP chat started elsewhere has no log, so it can't be read.
- The `cursor-acp` link must be on `PATH` for the launcher to offer it.
- Each new ACP agent is a small integration plus its server's command: the host, the log and the parser are shared (`src/agents/integrations/common/acp/`).
