# 0024: The flow daemon writes project files

Status: accepted

## Context

A project's record, `projects/<id>.json`, was written by each window. A browser is to add, rename and forget projects too (the web client is the main client on a Mac), and the daemon's machine may have no window. With two writers, a window found the other's save as an edit made outside gerdr: it stopped saving that project until the user reloaded.

## Decision

The flow daemon is the one writer of `projects/<id>.json`, as it is of features (ADR 0013) and project settings (ADR 0021). `projects::keeper` does it.

- `Request::SaveProject` sends the project whole, the names of the fields changed, and the digest of the file they were changed on. If the file is still that one, the project is written as sent. If another client saved meanwhile, only the changed fields go into the file. If the file is neither, it was edited outside gerdr: the answer is `Edited`, and nothing is written. The window then says so and waits for a reload, as before.
- `Request::ForgetProject` removes a project's two files, under the same rule.
- Every client is then sent `Reply::Project` with the id alone, and reads the file. What the file holds is not sent, as it may be older than what the client has saved since.
- A window's `Store::save` is unchanged for its callers: it waits for the daemon's answer, on a connection of its own. The daemon answers without its main lock, so its other work doesn't hold up a window.
- The first time, the daemon copies `projects/` to `projects-before-daemon/`.

## Why

- Fields, not whole records: a browser's rename and a window's layout touch different fields, so neither is lost and nothing has to be refused.
- The id alone, not the record: no versions are needed to tell an old message from a new one.

## Consequences

- While the daemon is down, windows save no project, and say "Flow not running". They save all of it once it runs again. A window that quits then starts a daemon first, to save.
- Two clients changing the same field: the last save wins. Workspaces are one field, but only the window showing a project changes them, under its lock.
- `state.json`, what a window keeps for itself, is still written by the windows.
- The move from the old single `projects.json` is still written by the process that loads it.
- `PROTOCOL` went to 13.
- It replaces ADR 0023's "it makes no projects": a client with no window can ask for one.
