# 0022: The flow daemon sets up a home repository

## Context

A home repository (ADR 0011) was made by hand: `git init`, a `.gitignore` for the repositories in it, Share, a commit, a GitHub repository. gerdr is to do it, for a project already there or a new one. ADR 0008 says gerdr writes a shared file and the user commits it.

## Decision

- The flow daemon does the whole setup: every git, `gh`, file write, clone and copy. A client sends what the user chose (`Request::HomeSetup`) and shows where it stands (`Reply::HomeSetup`, sent to every client at each step). It holds only what the user is typing.
- The daemon keeps a setup in `<data>/home-setup/<project>.json`. A failed step stops it, what is done stays, and Continue goes on from there. One the daemon ended in the middle of shows as failed. Nothing is deleted.
- gerdr makes the home's first commit. This is the one exception to ADR 0008: the user reviews the files first. Later edits (Add repository, Draft with agent) stay uncommitted.
- `git add` names each path. The folder may hold private files: what the user doesn't tick goes in `.gitignore`. It pushes only to a repository `gh` just made with `--private`, or to a url the user gives.
- The desktop still adds a new project to the list, as it writes the project file, and opens the workspaces once the setup is done.
- `home = true` in the shared file marks a home with no repository yet. A gerdr older than this can't read it, so it goes once the first repository is added.
- `PROTOCOL` stays: daemon and clients are always of one build, and a machine link never sends the new request.

## Why

- A setup takes minutes (clones, pushes). In the daemon it goes on with every gerdr quit, and a web client needs no code of its own but the form.
- Making it in a desktop first and moving it later would be built twice.

## Consequences

- The daemon has no terminal: a clone that needs a passphrase not in the ssh agent fails with git's error, and Continue goes on once it is loaded.
- A setup at work keeps the daemon from ending as idle.
