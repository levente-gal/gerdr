# 0036: A settings change is said once the flow daemon saved it

Status: accepted.

## Context

The flow daemon is the one writer of a project's settings (ADR 0021). The web view already asked it first: it sent each change with the stamp of the settings its page showed, and said the change only once the daemon had saved it. The window worked the other way round. It changed its own copy first, said so in a toast, wrote the project file, and later sent whatever differed from the daemon's copy (`settings_to_send`). When the daemon refused, because the settings had changed elsewhere or the file couldn't be written, the window rolled its copy back and took back the toast's Undo. So the window could say a change was saved when it wasn't. And a change made on the web meanwhile could be lost, or reported in words the web view didn't use.

## Decision

- A client sends every settings change to the flow daemon as a changed copy of the settings, together with the stamp of the settings it last heard of. It never sends without that stamp. The daemon refuses the change if its settings no longer have that stamp.
- The window changes its own copy only from what the daemon sends back: `SettingsSaved` or `Settings` in reply, or `Push::Settings`. Every place in the window that changes settings goes through one send (`Gerdr::save_settings`). That covers the settings panel, the machines panel, renaming or merging a machine, pairing repositories on a machine, adding a ticket repository, starting a project from its shared file, and the shared file's sync, Take, Port and Undo. For the few milliseconds until the daemon answers, the panel still shows the old value.
- Both clients say the change only after the daemon saved it. Both use the same words when it didn't:
  - `press::CHANGED` when the settings changed meanwhile;
  - "Couldn't save {name}'s settings: {why}" when the daemon couldn't write them (`press::unsaved`).
- An Undo is a new change, guarded the same way by the stamp of the settings the client has now.
- A hand edit of a project file is the one change still read first and sent after (`Store::hand_edits`): gerdr only finds it when it reads the file.

## Why

- A toast saying a change was saved is true on both clients.
- A change made elsewhere meanwhile is refused, not overwritten.
- One way in for every change: a new place that changes settings can't skip the stamp.

## Consequences

- `settings_to_send`, `settings_sent` and the window's rollback are gone. Saving a project file no longer marks its settings to send.
- With the daemon down, the window can't change settings: the change is refused and says why. Before, it was kept until the daemon came back.
- A writer that changed the store's project directly would now lose its change at the next `Push::Settings`. Every writer starts from a copy (`projects.project(id).cloned()`) instead.
