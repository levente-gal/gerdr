# 0009: Key routing is a UI model that returns effects

## Context

`Gerdr` holds the UI state and the compositor together. Key routing (`Gerdr::key_pressed`: a popup with every key, the menu, pastes, panels, the prefix, a chat, Esc, Ctrl+C) read and changed `Gerdr` directly inside smithay's keyboard filter, and handed back closures (`overlay::Later`). No test could build a `Gerdr`, so the routing was checked only live.

## Decision

Key routing is a function of plain data: `ui::keys::route(&mut Ui, &KeyInput, Key) -> Routed`.

- `Ui` is the UI model, a field of `Gerdr`. For now it holds the keyboard state: the keymap, the prefix, the keys kept from the apps, whether Ctrl is held from the prefix. The repeat timer's token stays on the shell.
- `KeyInput` is what the shell knows that routing reads: the popup with the keys, the one under the menu, whether a popup grabs, whether a file's tab cycles on this key. The shell gathers it as the key comes.
- `Routed` says whether the key goes on to the app, and lists `Effect`s: data, not closures.

Inside the keyboard filter only "pass or keep" is decided. The shell runs the effects after it, in order (`Gerdr::run_effects`). A popup's own key handling stays on `Gerdr` (`Effect::PopupKey`); routing only says which popup gets the key.

## Why

- Every routing step is tested with key sequences, no compositor needed.
- Effects as data can be asserted; closures can't.
- Nothing changes focus inside the filter any more.

## Consequences

- A new routing rule is a change in `ui::keys` with a test, and maybe a new `Effect` that the shell runs.
- Popups still take `&mut Gerdr` (ADR 0005). Moving their state into `Ui` is later work, one surface at a time; a panel's sender stays on the shell.
- Pointer input is not part of the model yet.
