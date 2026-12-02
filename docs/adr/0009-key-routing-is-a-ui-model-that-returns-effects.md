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
- Popups still take `&mut Gerdr` for what they do (ADR 0005). Their state moved into `Ui` where it holds no sender (see Popup state below); a panel's sender stays on the shell.
- Pointer input joined the model later (see Pointer below).

## Pointer (added with increment 2)

Pointer routing follows the same shape: `ui::pointer::{press, release}` take `&mut Ui` and a `PressInput`/`ReleaseInput` of hit facts, and return `Effect`s; `Ui::mouse` holds what is held and dragged and the counted presses. The cursor's shape over the chrome is `ui::pointer::cursor`.

- Two steps only show whether they took the input by doing it: a text field's wheel and stopping flung lists. The wheel returns an ordered list of `WheelTo` targets the shell tries in turn (a field or a chat not under the pointer passes it on). A press reads `flung` after the shell tried stopping the flung lists.
- Hover and tooltips on motion stay in the shell: each region lights its own.
- `Ui::mouse` holds at most one grab (`Ui::mouse.grab`, a `ui::pointer::Grab`): a divider, a row, tab or pane moved (with where a pane would land), a scrollbar's thumb, a chat's scrollbar, a text field's or the diff's selection, text selected in the scrollback viewer, on the feature page or in a chat (`Grab::Text`, which says only whose text it is: the selection stays with its owner), or a Reload held. A new press replaces it; the release ends it with one `Effect::End(Grab)` that the shell runs. Motion is one `match` on it, the cursor reads it, and "is something dragged" checks are named methods on `Grab` (`moves_layout`, `holds_layout`, `grabbing`…). The edge timer of a selection held past its text lives on the grab, and only the active grab's runs; the scrollback viewer keeps its own, as its list scrolls by rows a second. This replaces the planned move of the drag states into a `Ui::pointer`, which was never done.

## Popup state (added with increment 3)

The popups and panels over the apps (`Ui::overlays`), what the pointer is over in the chrome (`Ui::hover`) and the toasts (`Ui::toasts`) are part of `Ui`.

- A popup says whether it shows from the UI model alone (`Popup::open_in(&Ui)`). One whose state still shares a struct with a sender, or has its own field on `Gerdr`, answers `None` there and says in `Popup::is_open(&Gerdr)`: the identity dialog, the repositories panel, the criteria strip, the file's tab and the chat. A test lists them, so moving one is a seen change.
- `serial` and `takes_paste` read `&Ui`; `has_keys` keeps `&Gerdr`, as only the file's tab and the criteria strip, both on `Gerdr`, answer it.
- `KeyInput::of(&Ui, open)` builds what key routing reads from the popups open, so a test opens real dialogs in a `Ui` and routes keys to them.
- A name being typed (`Rename::key`, `Rename::kept`) and the screenshot viewer (`ShotViewer::key`, `ShotViewer::press`) decide on their own struct and return an `Outcome`, as the other dialogs do; the shell applies it (added with increment 4).

## The shell's feature glue (added with increment 5)

The `gerdr_*` files of `features/` touch no compositor state; they were untested only because `self` is a whole `Gerdr`. Their decisions move onto `Features` and `Feature` and return outcomes the shell runs, as `ship_ask` does. They are not part of `Ui`.

- A probe coming back: `Features::probed` keeps the last read and returns the `ProbeEffect`s in order (`features/probed.rs`); `gerdr_watch::feature_probed` runs them.
- The code read: `Feature::code_read -> CodeIs`; the criteria read: `Feature::criteria_read`; a squash merged: `Feature::squash_merged -> Merged`. The shell saves, moves the cursor, shows the toasts and pushes the bases.
- The feature panel (`features/panel_model.rs`, increment 6): `FeatureTab::sync -> Synced` parks and unparks the panel for the shown tab; `FeaturePanel::after_key(before) -> Vec<KeyEffect>` says what a key moved (reveal a repository or card, settle the criteria's search, read the sources again); `Feature::tick_step -> TickStep` picks how the current stage is marked done; `PanelOutcome::guard -> Guarded` says when an outcome takes a feature another machine writes over first. `gerdr_panel.rs` probes, scrolls and asks.
- The feature tab (`features/tab_model.rs`, increment 7): `FeaturePanel::click(hit, feature, ClickFacts) -> (Option<PanelOutcome>, Vec<TabEffect>)` moves the panel for a click and says what the shell does around it (the search, Code review's buttons, copy, a hint, the menu, read the sources, reveal a card); the shell reads `ClickFacts` for the hit clicked (drawn cards, criteria rows, notes, slugs, chips, running work, Ship rows, page button actions). `FeaturePanel::tip` gives a hover's text, the shell its spot (`tip_spot`). `note_owns` says whether a click is the note's own card.
- A ship run (`features/ship_model.rs`, increment 8): `Feature::shipped` keeps what ran, the pull requests and the pushed branches, ticks Ship when all is open and no squash follows, and returns `Shipped {Failed, BasePushed, SquashOnly, Opened}`; `Feature::squashed` keeps a squash's end and returns its hook toasts and failure; `split_ship` parts a ship's steps. The shell saves, starts the squash and says.
- A ship's end (`features/ship_model.rs`, increment 9): `Feature::finish_ship` finishes it at Ship, shipped or not, and returns what is said; `Feature::settle_ship_plan` unticks removing the worktrees once not everything merges; `Feature::tick_ship_after` flips an Afterwards tick or returns why not; `ship_steps` lists the Ship confirm's lines. The shell saves, says and asks.
- Taking repositories out and removing a feature (`features/removal_model.rs`, increment 10): `Feature::repos_refusal` says why repositories can't leave (busy, then shipped, then `removal_refusal`); `Feature::repos_removed` drops those gone, keeps them as context when asked, and returns what went and what failed by key; `Feature::removal_question` words the confirm, abandoning an open feature. The shell checks folders in use, names the repositories, saves and says.
- The new feature dialog's clicks, linking and context repositories (`features/link_model.rs`, increment 11): `NewFeatureDialog::click` decides what a click on a part does and says when the project picker opened; `Feature::linked` takes in linked projects and the repositories joined; `Feature::drop_context` and `Feature::restore_context` move a context repository out and back, leaving one held since; `FeaturePanel::found_repos` takes in a source's repositories keeping the selected row. The shell finds projects and branches, saves, says and sets up.
- A sandbox's stop and start refusal (`features/stages/sandbox_model.rs`, increment 12): `Feature::sandbox_stopped(StopFor)` keeps what each way of stopping keeps (a reset its machine, a stop its data); `sandbox_start_refusal(feature, stopping, has_commands)` gives the first reason it can't start. The shell says, saves, opens the commands dialog and starts again.

## The repositories panel (added 2026-12-01)

The repositories panel follows the same shape as the feature glue: it decides on its own data and the shell runs what it returns. It is not part of `Ui`; moving it there is a later piece.

- Which diff an event goes to is one rule: `Shown::of(worktree, panel, review_tab, inline)` takes the first open in that order (`git::worktrees::diff`). `Gerdr::diff_shown` feeds it; input matches on it once, sending the worktree diff, the review tab and the inline review down the worktree diff's path, the panel to its steps, and nothing open nowhere.
- The shell builds an `Env` once per event (page, density, the tree's share, the comment's columns, the sheet's rows, the time, a fetch under way, whether reads can start). The steps on `Repos` (`key`, `press`, `hit`, `scroll`, `scroll_tick`, `stand_at`, `drag`, `refresh`, `select_line`, `diffs_read`, `edited`, `view`) take it, build the panel's `Ctx` themselves and return `RepoEffect`s: read diffs or a log, save the review or the folds, say what a held press drags, replay held keys, or `Do` the panel's `Outcome`. `run_repo_effects` runs them in order. The shell never names `Ctx` and writes no panel field, except the hover the pointer lights.
- The jobs' sender, stop flags, ids, the check under way and the fetches live in `RepoJobs` on `Gerdr`. Which diffs are fresh stays on `Repos`, since whether a read is needed is the step's to say.

## Panel jobs (added 2026-12-01)

A panel whose data shared a struct with what sends to it is split in two: the panel's data goes into `Ui`, so it says from the UI model whether it shows (`open_in`), and its senders and the work in flight go into a `<Panel>Jobs` struct on `Gerdr`. Its key, click and scroll return an outcome or effects, and the shell writes none of its fields itself: it calls steps on it. A panel takes only the pieces it needs: no `Env` if no step reads layout facts, no jobs if it has no sender.

- The worktrees popup: `WorktreesPanel` (the popup and the one put aside for a worktree's diff) in `Ui::overlays`; the deletes, checkouts and squashes under way and their sender in `WorktreeJobs`. `Popup::scope` and `Popup::hovered` are the steps the shell used to write by hand.
- The inbox panel: `InboxPanel` (the panel and what was being written when it closed) in `Ui::overlays`; the senders of the issues' rounds and the panes' text, and the panes being read, in `InboxJobs`. The issues, the inbox file and the panes' text it lists stay in `Inbox` on `Gerdr`: data read for it, not the panel's. It needed no new step: the shell already only called the panel's.
- The machines panel and the connect a machine dialog: `MachinesPanel` was in `Ui::overlays` already; the dialog and what was typed in it when it closed are `ConnectDialog` there now. The link threads' senders and serial are in `MachineJobs`. The machines, their links and what is known of them stay in `Machines` on `Gerdr`: the panel's data, not the panel. New steps: `ConnectDialog::open`/`offer`/`cancel`/`connected`/`stop`/`connect`/`click`/`progress`/`failed`, and on `MachinesPanel` the edit form's `edit_done`/`edit_error`/`edit_ok`/`edit_trying`/`edit_stopped`/`edit_failed_at`/`renamed_back`, so the shell writes none of their fields.
- The chats: each stays its pane's own (`PaneChat`), not in `Ui`. The readers, the typing of lines, the mode switches and what is in flight with them are in `ChatJobs`; what the chats show (live events, waiting rows, turns, side questions, modes) stays in `Chats`. A press returns `ChatDo` from the pure `press_hit`, the same one a key returns, and `Gerdr::chat_do` runs either. The list's scroll is a field of `PaneChat`, moved by its `wheel`/`page`/`scroll_to`/`scroll_tick` steps. The held scrollbar and the held press selecting words are the pointer's grab (`Grab::ChatBar`, `Grab::Text`).
- The features: their work off the thread is in `FeatureJobs`: the sender, what runs, since when and what it waits for, the Ships waiting for a read, the code graph builds, the summaries tried, the tails read and the timers, and with them the stage agents watched, the leases under way (taking, handing, kept, taking back, claims), Build's state, the own and research agents' tabs seen gone, the research read, and the features being made from a retro, a seed or the phone. The tasks panel, the strip of what runs and the "busy" checks read it. The new feature, project commands and finding dialogs are in `Ui::overlays`, with the commands' and findings' drafts and the serial of the last dialog opened; their glue answers `open_in`. The feature tab is `FeatureTab` in `Ui::overlays`: the panel shown, those parked, the feature last shown by project, the one pending its project, what the Ship sheet asked and the feature shipping just closed; its glue answers `open_in`, and `FeatureTab::sync` takes the features it reads. The shell writes none of its fields or its panel's: it calls the steps in `features/tab_steps.rs` (`wait_for_project`, `take_just_closed`, `keep_asked`, `panel_of_mut`, and on `FeaturePanel` `show_review_view`, `review_shows`, `press_bar`, `reveal`, `press_text`, `search_for`, `next_match` and the rest; the criteria search's own are `Search::clear`/`type_in`/`key`). The features themselves and what is read of them stay on `Features`.
