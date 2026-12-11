# 0023: gerdr builds without its window

Status: accepted

## Context

The flow daemon (ADR 0013, ADR 0014) and the web server (ADR 0018) run with no window, yet were only built as part of the whole gerdr, with smithay, Wayland and winit in it. A machine with no desktop had to build all of those to run `gerdr --flow` or `gerdr --web`.

## Decision

The window is a Cargo feature, `desktop`, on by default. `cargo build --no-default-features` leaves it out, and smithay, Wayland and winit with it.

- That gerdr runs `--flow`, `--web`, `sandbox-ask`, the agents' hooks and the ACP host. Started as the window, it says "this gerdr has no window" and ends.
- Code that needs the window is in a child `desktop.rs` of the file it belongs to, behind one `#[cfg(feature = "desktop")] mod desktop;`; a file that is all window code is left out whole. What both need stays in the file itself, on `Engine` or on plain data.
- Only libraries nothing but the window uses are left out. `resvg` and `cosmic-text` stay: pictures in docs are drawn for browsers too.
- `check-headless.sh` fails when one of the window's libraries is in that build, when it doesn't build, or when a test fails. It runs before each merge (`docs/feature-checklist.md`, G1).

## Why

- A feature, not a crate each: `impl Gerdr` blocks are all over the source and must be in `Gerdr`'s crate, so crates would mean taking the window's state apart first.
- A check, as nothing else notices: the usual build has the window on, so window code in a shared file breaks only the build without it.

## Consequences

- Checking a branch takes a second build, and a second run of about 2,700 tests.
- A test that needs the window has `#[cfg(feature = "desktop")]`.
- Code only the window uses may stay in a shared file. The build without it allows unused code and imports, so it doesn't say which those are; the usual build still warns of code nothing uses.
- Keys are read without xkb there: no keyboard layout, and `keys/headless.rs` names the keys.
- It counts as another build of gerdr: on one machine, the usual gerdr's window replaces its flow daemon, and its web view then says to restart. It is for machines with no window.
- It makes no projects and sets up no live hooks in the agent CLIs: the window does both.
- macOS is not covered: the `sys` seams (ADR 0017) have Linux code only.
