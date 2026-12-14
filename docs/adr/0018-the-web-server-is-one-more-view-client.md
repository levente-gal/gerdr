# 0018: The web server is one more flow view client

Status: accepted

## Context

ADR 0016 made every client hold only a flow view and change the flow only by commands, so that a client with no herdr and no machine links could show and drive the whole flow. The phone (`gerdr --phone`) is today served by a gerdr, from that gerdr's own state, and reaches only what that gerdr shows. A browser should reach every feature the flow daemon holds, whether a gerdr is open or not.

The engine's effects still carried gerdr's UI pieces: a toast's button and the toasts to drop were a `MenuAction`, an ask's buttons a `confirm::Then`. They crossed the wire through a translation that dropped every action it did not know, with a warning. A browser cannot read either type.

## Decision

The web server (`gerdr --web`, today's `gerdr --phone` grown up) is one more flow view client of the flow daemon, beside the desktops.

- It forwards to the daemon only `Load`, `Subscribe`, `Command`, `DiffOf` (ADR 0020), `Chat`, `Settings` and `SetSettings` (ADR 0021), `SaveProject` and `ForgetProject` (ADR 0024), `RunCommands` (ADR 0025), `Review` (the review comments, ADR 0026), `LiveHooks` (gerdr's hooks added to the agents' files once the page has asked, and taken out again), and a new project's home setup (ADR 0022): looked at, started, gone on with, its files copied, and dismissed (also for a forgotten project). It never asks for an agent to draft a home's files. It never sends `Quit`, `Lease`, `View`, `Facts` or `RetryMachine`: those are a desktop's or another daemon's. It has no other way to a desktop: the phone socket a gerdr once listened on is gone.
- An agent's chat is a command too (`Act::Chat`): typing, switching, compacting, answering its asks. The desktop running the project's flow does it with its own chat, which holds the asks and side questions and tells the daemon what it holds in its facts; with none, the daemon does it: it types through its lines thread, follows side questions, holds a reply for a compact, and listens for the agents' hooks of every session no desktop listens for, holding their asks. What the page shows beside the pane's screen is `Request::Chat`, read from whichever holds it.
- It listens on localhost only, and is reached from other devices through `tailscale serve`. It has no login of its own: it can start agents, which run commands on this machine, so reaching it is remote code execution, and the tailnet is the only gate.
- An effect's buttons are **flow buttons** (`flow::button::Button`): have the flow do a command, open a target (a feature, a file to review, a setup or sandbox log, where its checks are set), pause the agents, or pick the fix round's agent. Each client does them its own way: a desktop maps each to the menu action or confirm its own toasts have, so it still saves the open review or asks first; a browser sends the command or opens its page.
- Stopping research is a command (`Act::StopResearch`): the daemon closes the research agent's tab, and its watch takes the research as stopped. No client closes the pane itself.
- Code review's comments and viewed files are the daemon's (ADR 0020), so both clients see and send the same ones.

## Why

- One daemon holding the flow, and clients that only view it, is what ADR 0016 built; a second kind of client needs no new rule, only the same one kept.
- A desktop type on the wire tied every client to gerdr's UI, and an action the translation did not know was lost without the user knowing.
- Localhost behind `tailscale serve` keeps an endpoint that starts agents off every network but the user's own, with no password to leak or forget.

## Consequences

- This replaces ADR 0016's "the engine's effects still carry gerdr's UI pieces"; gerdr still writes the project file, but for its settings: the flow daemon writes those (ADR 0021).
- A flow button no client here has a menu action for is dropped on the desktop with a warning; the web client must handle every one.
- A stage reopened by a flow button still gets the desktop's checks first (its pull requests' CI read off the thread, and the ask while the next stage's agent runs); a browser gets only the daemon's own (the stage's lock, and whether it is done).
- The toast after reopening a stage has no Undo: marking it done again picks its command from the feature on the desktop.
- `PROTOCOL` went to 4, and to 10 with the chat acts.
- A desktop that starts takes the live socket of its session over: the asks the daemon held there go back to the agents' own menus.
- What a reply held for a compact can't send comes back to the side that holds it: the web's reply box with no desktop, the desktop's chat with one.
- Starting a feature from an issue in a browser has no dialog: the start goes on once the issue is read (`WebIssue`), titled after it.
