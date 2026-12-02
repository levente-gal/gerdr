# 0010: An agent's pane is acted on only through the agent driver

## Context

The desktop chat (`chat/view.rs`) and the phone (`phone/mod.rs`, its own process) each had their own code for every action on an agent's pane: typing a line, switching mode, picking a model or effort, compacting, opening the agent's own menu and answering what it waits on. The copies drifted. The phone checked neither that the agent, not its shell, was in front, nor that it was paused; it typed a raw digit into a waiting menu, where Claude takes it into its free-answer row; its lines lost the Enter retry, as the `Herdr` that watched them was dropped after the send. The desktop typed a line into an agent waiting on an approval, whose Enter approved it. No test reached the phone's handlers.

## Decision

Every action on an agent's pane goes through one module, the agent driver (`chat::drive`):

- `Driver::new(pane_io)`, `act(pane, Facts, Act) -> Result<Done, Refusal>`, `tick(now, paused) -> panes that ignored every Enter`, `watched() -> panes whose line isn't seen taken yet`.
- `Act` names the action: `Line`, `Mode`, `Model`, `Effort`, `Compact`, `Open(Menu)`, `Pick`, `Search`, `Answer(WaitKey)`. `Done::WriteIt` says a digit picked the agent's free-answer row: nothing was sent, the caller focuses its reply box.
- Before every action, in order: the input checks (a model id, an offered effort, search text); the agent and what it can do; one guard (agent in front, not paused, no side question answering, not Blocked but for `Answer`, `Pick`, `Search` and a `Line` to a plan menu, which it leaves first, or to a menu with a free-answer row). `Facts` carries what only gerdr knows (paused, a side question answering); the phone passes them unknown.
- `Refusal` carries its words whole and its kind (`Guard`, `Input`, `Unsupported`, `Herdr`, `NoMenu`): the desktop shows the words, the phone maps the kind to 409, 400, 404, 502, 504.
- One wait rule: a poll every 150 ms, given up after 5 s, counted in polls. Menu keys go one at a time, 150 ms apart (Cursor drops keys sent together).
- The driver holds the Enter-retry watch of the lines it sent; whoever holds a driver ticks it.
- Pane I/O is a port (`drive::Pane`: the agent, process info, the screen, keys, pasted text, wait). `Herdr` is one adapter, a fake that steps through screens and records what was sent is the other. Tests cross only `act` and `tick`.

The desktop runs its driver on its lines worker, in order, and asks it to tick from the compositor's thread with the panes paused then; every line the desktop types to an agent goes through it, a stage's too, with what gerdr knows (`Facts`) only for the chat's. The phone holds one driver per herdr session, ticked every second.

## Why

- One guard: a new action or caller can't skip it.
- The phone gets the desktop's behaviour, and keeps working with gerdr down.
- What the pane does to a line, a mode key or a menu is tested with screens, no herdr needed.

## Consequences

- A new action is a new `Act` variant with its test. Neither the phone nor the desktop sends keys or text to an agent's pane on its own.
- Out of the driver: side questions (`chat::btw`), closing a pane, the desktop's picker views, a bare `/model` opening the picker, a failed line back in the draft.
- Desktop actions wait on each other: a mode switch holds up a line to another pane for up to 5 s.
- `Facts` are read when the action is queued; a pause pressed after that isn't seen.
- The chat's next-mode key is a switch to the mode after the one shown: with no mode shown, it says so and presses nothing.
- Until the machines hold drivers of their own, `Herdr` keeps its own watch for their lines.
- A stage's line to an agent waiting on an approval is refused, and kept as not told, where its Enter once answered the approval.
