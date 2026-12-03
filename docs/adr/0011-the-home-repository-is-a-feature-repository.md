# 0011: The home repository is a feature repository, and its worktree is the feature folder

## Context

Some projects keep their repositories inside one more repository: a home repository (ao-app) holds the team's agent files, `.gerdr/project.toml`, the glossary and the decisions, and ignores the repositories under it. gerdr made that folder the root and left the home out of features: no worktree, no branch (commit 2695fbf5). A feature's folder linked the home's files in instead.

So nothing a feature did to the home could ship. Project memory was committed straight onto the home's main after Ship, a retro feature had to edit the home's main by hand, and a change to the team's agent files or shared project file went around the feature workflow.

## Decision

A project whose root is a home repository (`layout::Root::home`) puts the home in every new feature, like any repository it changes.

- The home's worktree is the feature folder, `<root>/.features/<slug>/`, on `feature/<slug>` from its usual base. The other repositories' worktrees sit inside it, which the home ignores as its main checkout does.
- It is always in, with no tick, and can't be taken out (`layout::removal_refusal`). A project with a home uses this layout with one repository too.
- It is made first and taken down last: removing its worktree removes the folder and whatever is still in it, so it stays while a worktree inside it does.
- Nothing of the root is linked into the folder; setup copies the home's ignored files as it does any repository's.
- Prompts, plans and reviews treat it as a normal repository. Build puts terms and decisions that span repositories in its `GLOSSARY.md` and `docs/adr/` and commits them there, instead of the data folder gerdr applied to main after Ship.
- It ships last, its pull request linked with the others'. With no commits it is left out like any repository.
- gerdr keeps reading the home's settings from its main checkout: a feature's change to them counts once it merges.
- Features made before this keep their old folder.

## Why

- Ship shipping the home is the point: one branch per feature, reviewed and merged with the rest, instead of commits onto main nobody reviewed.
- The worktree being the folder means agents started there are in the home as it is on the feature's branch, with its CLAUDE.md, agent files and skills, without links.
- Two features changing the home conflict as two features changing any repository do, at Ship, with no lock.

## Consequences

- A path in the feature folder can be under two worktrees: lookups take the deepest (`review_import::place`, `plan_review::locate`).
- `feature-docs` and `graphify-out` at the top of the folder go in the home's exclude file, or the home would show them as changes and Ship would stop.
- A home that doesn't ignore a repository under it shows that repository's worktree as untracked in the feature, as it would in main.
