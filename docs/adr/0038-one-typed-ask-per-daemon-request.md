# 0038: One typed ask per daemon request

Status: accepted.

## Context

The desktop, the web server and another machine's daemon all ask the flow daemon things (ADR 0016, 0018). Before this decision, each client wrapped each request in a function of its own: about ten on the desktop (`flow_runs`, `flow_standing`, `flow_review`, `flow_home_ask`, the settings ones) and ten more on the web (`run_standing`, `live_hooks`, `keep_project`, …). Each matched the daemon's `Reply` by hand. Many answers came inside `Reply::Done { value }` as JSON, so each client guessed the answer's type again, and a wrong guess showed only at run time.

Some requests answered several types. `RunCommands` answered a standing, a console or nothing, depending on what it asked; `HomeSetup` answered a pane only for `Draft`. The web's allowlist of what a browser may send was a list kept apart from the requests, so a new request could be let through by mistake.

## Decision

- Each kind of request is a type in `flow::ask` that implements `Asked`: its `Answer`, and `answer(Reply)`, which reads that answer out of the reply once. A reply that isn't the answer is `Failed`: `Down` (the daemon didn't answer), `Refused` (the flow said no, with a level), or `NotDone` (it failed, or the answer didn't read).
- Every client asks through `ask::ask(asked, call)`, where `call` is the client's way of sending: `Conn::ask`, the desktop's `flow_ask` and `flow_ask_told`, the web's `flow_link::ask`, and a machine's `Peer::ask`.
- Each kind answers one type. Run commands' standing and console, and home setup's draft, are requests of their own (`RunStanding`, `RunConsole`, `HomeDraft`). Protocol 25.
- The wire stays as it was: answers inside `Reply::Done` are still JSON there, read into the kind's type in `answer`.
- Each kind says whether a web client may ask it (`Asked::FROM_WEB`, no default). The web's `forwarded` reads it, in a match over `Request` with no wildcard.
- `Command` keeps `Outcome` and its `Done { value }` until its answers are typed. `Reply::Chat` stays JSON on the daemon; `ChatOf` reads it as `PaneChat`.

## Why

- An answer is read in one place per kind, so a field renamed on the daemon breaks there, in its test, not in each client.
- The clients keep only what is their own: how they send, and what they do with a failure (the desktop's toast and "Flow not running", the web's relink).
- A new request can't reach a browser until its kind says so.

## Consequences

- A new request adds a kind with its answer type, not a wrapper in each client.
- A desktop and a daemon of different builds speak different protocols: one is told to quit, as before.
