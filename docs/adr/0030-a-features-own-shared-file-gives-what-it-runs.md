# 0030: A feature's own shared file gives its setup, Verify, clean-up and prepare commands

Status: accepted. Supersedes the wait for Take shared of these commands (merge f3c04a65, and 8ddd21d1 for new projects). Amends ADR 0008.

## Context

The shared project file (`.gerdr/project.toml`, ADR 0008) was a starting base. The user's own project file held the commands features run on their own: `workflow.setup`, `workflow.verify`, `workflow.cleanup` and `workflow.prepare`. A team change to them was never taken quietly. It was marked Shared changed and waited for Take shared, and the whole `verify` map was one item. If the user had changed any repository's list, a new repository's checks the team added never ran. In one project the home repository's self-tests were in the file but never ran, and a retro then wrote a comment saying they weren't a Verify entry.

The start commands already go the other way (ADR 0028): what the team wrote is what starts.

## Decision

A feature reads these keys, and `workflow.verify_timeout`, from the shared file in its own feature folder each time it runs them (`Store::workflows`, `shared::LIVE`):

- **Which file.** If a worktree of the project is the feature folder (the home repository's, or a single repository's), the file comes from that worktree, so a branch brings its own file, as CI does. Otherwise (a home folder that isn't a git repository) the file in the home folder is used. A linked project reads its own feature folder the same way.
- **Per repository.** The file's list for a repository (or `_feature`) replaces the project's. A repository the file doesn't name keeps the project's list. The file's time limit, where it sets one, replaces the project's.
- **No file.** The project's lists, quietly.
- **A file that doesn't read.** Verify fails with the file's error, and Ship waits on Verify. Setup fails with it, and a sandbox doesn't start. Clean-up runs the project's commands and logs the error, so a removal is never refused over a typo.
- **No trust question.** The file is in the feature's own branch, which the user is building.
- **Verify's page** names the repositories whose checks come from the shared file, once any do.
- **Settings.** For the repositories it covers, the settings page (desktop and web) shows the home's file's lists and time limit, read-only: changing them means editing the file. The stored lists stay and serve only as the fallback.
- **Shared sync.** For these keys, the user's side is the file's lists over theirs, as features get them. A team change is never taken and never marked; the base follows the file. No toast says so. A list only the user has still shows Changed or Only yours, for Port to shared. A project made from a shared file now takes these keys too, as a fallback copy.

## Why

- One source per repository: the checks the team wrote are the checks that run, on every machine and in every feature.
- A branch that adds a slow check can raise the time limit in the same commit.
- Reading the feature's own branch is how CI already behaves, so an old feature keeps its branch's file and nothing special is needed.

## Consequences

- Take shared, its Shared changed mark and its toast no longer exist for these keys. "Runs on its own: read it first" is gone from the Shared file page.
- A user who wants a repository's checks to differ from the team's edits the file in the branch, or ports their list to the file.
- Removing a repository's list from the file makes features fall back to the user's stored list, not to none.
- The file is read on every call, cached by its change time and size, so pages that draw often parse it only when it changes.
