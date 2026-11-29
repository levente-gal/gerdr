# 0005: Each popup is one module; input names none

## Context

Every popup, panel and dialog gerdr shows over the apps is an `Overlay`, stacked in one order (`Overlay::ORDER`). Before this, each popup's glue was spread over five files: `overlay.rs` (open, covers, hover, wheel), `input.rs` (press, keys, controls, fields, pastes, held keys, close), `chrome/mod.rs` (paint), `main.rs` and `state.rs`. Each popup appeared in about ten matches, and adding one meant finding all of them. The project commands dialog alone had 25 wiring sites outside its module.

`input.rs` kept a second `Overlay` enum (the popup with the text field) and an `Intercepted` enum (one variant per popup's outcome), mapped to the first by hand in five places. A name being typed and a chat's reply box skipped the stack through an if-chain, which checklist item O1 forbids. What a press outside a dialog did was each dialog's own choice.

## Decision

Each popup is a unit type in its own module, implementing `overlay::Popup`:

- `facts()` declares what it is (`Facts`): its class, whether it grabs, how it takes the keys, what the prefix may do over it, its toggle key, what a press outside it does, whether it has a text field.
- The rest of the trait answers for it: open, has the keys, covers, panel, press, control, text cursor, hover, unhover, wheel, key, close, makes way, serial, paste, repeat, and its text field.
- A key's outcome comes back as `Later`, run once the keyboard is free.

`Overlay::glue` is the one match that names every popup. The router (`overlay.rs` below its marker, and all of `input.rs`) walks `ORDER` and asks the popups. A test fails if it names a popup. A second test checks every popup's facts against its class's rules: a dialog with a field stays on a press outside it, one without is cancelled, a panel has a toggle key and closes, and so on.

Rename and Chat are popups in `ORDER` like the others.

Paint keeps its own match over `ORDER` in `chrome/mod.rs`, with its typed view and cache per popup. It already paints in the input order, and moving it behind the trait would need type-erased views and caches.

## Why

- Locality: a new popup, or a fix to one, is one module.
- The UX rules for popups (O1, O3, O6, K2's close) are checked by a test over every popup instead of by review.
- The second `Overlay` enum and `Intercepted` are gone, and with them the hand maps.

## Consequences

- A new popup adds a variant, a place in `ORDER`, one arm in `glue` and its module's `Popup` impl. The facts test then says which rules it breaks.
- Behaviour that was special for one popup lives in that popup's impl (the switcher's paste serial and held keys, the finding dialog's field, the menu's wheel).
- Clicks and hover still rebuild the popup's layout. Keeping the layout that was drawn is candidate 10.
