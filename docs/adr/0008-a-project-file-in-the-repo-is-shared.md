# 0008: A project file in the repository is shared

## Context

A project lived only in each user's own file, `~/.local/share/gerdr/projects/<id>.json`. That file is a snapshot gerdr rewrites as it runs: herdr ids, absolute paths, agent sessions (`claude --resume <uuid>`), and pane commands saved as their argv (`/home/me/app/.venv/bin/python /home/me/app/.venv/bin/celery …`). A teammate couldn't start the project from it. Workflow settings were each user's own on purpose (docs/features.md, Teams), and only `.gerdr/team.toml` lived in the repository.

The same file also held the workspaces a user opens beside a project (gerdr's own repository, `~`, the Cursor app), so even a cleaned copy would hand a teammate someone else's desk.

## Decision

A project's home folder may hold `.gerdr/project.toml`, in git: the **shared project file**.

- It is a starting base, not the project. A project made on a folder with the file takes its start and stop commands, tickets and portable workflow keys, and opens its workspaces with their tabs. What gerdr changes afterwards stays in the user's own file. Only an explicit Port to shared writes back into it, an item at a time; the user commits it.
- It holds what holds on any machine: workspaces by folder relative to the home, tabs as rows of leaves (`zed`, `shell`, a page, a command as typed), repositories by folder and URL, and the workflow keys `ignore`, `base`, `ship`, `setup`, `cleanup`, `copy`, `verify`, `verify_timeout`, `run`, `prepare`, `sandbox_outside`, `sandbox_url`, `sandbox_pages` and `retro`.
- It never holds what is one user's: agents and their sessions, `agents`, `skills`, `machines`, `machine_folders`, `sandbox_env`, `allow_same_reviewer`, absolute paths, runtime ids.
- It is apart from `team.toml`: a project can share its setup without being a team's.
- Share writes it from a project once (commands as typed, what can't be shared listed at its end); after that Share opens it.
- A project's home folder is the repository (or folder with a shared file or team settings) that holds the most of its workspaces, not the folder all of them share: a workspace in `~` no longer makes `~` the home. Start and stop commands run there.

## Why

- Cloning the home repository and adding it as a project gets a teammate the setup the team means, in seconds.
- Keeping the user's own file as the project means nothing a teammate pushes moves a user's desk from under them.
- Writing commands as typed is the only form that holds on another machine.

## Consequences

- The "workflow settings stay each user's own" rule is now: the portable keys are shared, the rest stay each user's own.
- Later increments add the user's own changes kept against the file (Take shared, Port to shared), sides as a sidebar group, and cloning missing repositories.
- A project whose workspaces were spread with a side in `~` now runs its start and stop commands in its repository, not in `~`.
- Amended by ADR 0030: features read `setup`, `verify`, `verify_timeout`, `cleanup` and `prepare` from the file in their own feature folder each time they run them, over the user's own. For these keys the file is the source, not a starting base.
