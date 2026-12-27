# 0034: A stage's daemon flow lives in `flow/`

Status: accepted.

## Context

Since ADR 0013 the flow daemon alone writes features, so each stage's `impl Engine` methods are the daemon's code. They stayed in `src/features/stages/*`, `src/features/shipping/*` and `src/features/pr/*`, in the same files as the stage's types, its View code and, beside it in `X/desktop.rs`, its desktop code. A file's folder no longer said which process runs it. 373 of the `Engine`'s 486 methods were visible to the whole crate, so any stage file could call another stage's internals, and nothing showed which methods are the daemon's ways in.

## Decision

- A stage's **stage flow**, its `impl Engine` half, lives in `src/flow/`: `features/stages/X.rs` → `flow/stages/X.rs`, `features/shipping/X.rs` → `flow/shipping/X.rs`, `features/pr/X.rs` → `flow/pr/X.rs`. One file in, one file out: no merges, the same name. Tests that build an `Engine` go with it.
- Its types, its View code, its free functions and `X/desktop.rs` stay in `src/features/`.
- The daemon's other ways in go to `flow/` too: what it does with a thread's result (`daemon_done`, `flow/gerdr_state.rs`), probes and the patch watch (`flow/gerdr_watch.rs`), and the busy work they share (`flow/access.rs`).
- The `Engine` methods in `src/machines` stay there: links to other machines are an area of their own (ADR 0016).
- An `Engine` method is private when only its own file calls it, `pub(in crate::flow)` when other flow code calls it, and `pub(crate)` only when code outside `flow` calls it, with a line saying who.
- Calls between stages keep their shape: Ask for a fix (`fix_input`, `send_to_build`, …) and Ship's run in `flow/shipping/run.rs` are called as before. (Asking for a fix is `start_fixes` since ADR 0041.)

## Why

- Where a file is says which process runs it: `flow/` is the daemon's, `features/` is shared by the clients and the daemon.
- With the narrow visibility, the compiler shows what calls into a stage's flow from outside `flow`, and what each stage takes from the others.

## Consequences

- A new stage's `Engine` code goes in `flow/stages/<stage>.rs`, beside the rest of the daemon. Its types and pages go in `features/stages/<stage>.rs`.
- Items in `features/` that a stage flow uses are `pub(crate)`. Some were private to their file before.
