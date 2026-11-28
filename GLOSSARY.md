# Glossary

**Retro**: an optional look back at a shipped feature. Its own agent reads what gerdr kept of the feature and writes proposals shaped as a brief (`retro.md`). Approved, the retro becomes a new feature that starts at Plan. See ADR 0001.
_Avoid_: retrospective stage, post-mortem.

**Context**: how many tokens an agent's last turn sent its model, against the model's window ("context 84k / 1M"). Kept on each stage run and fix round, so it shows how full the agent ended.
_Avoid_: context window (that is only the model's limit), context repo (a repository a feature reads but doesn't change).

**Milestone tokens**: how much a Build agent's context grew while it built one milestone, read when its tick was first seen. A fresh agent's first milestone counts its whole context.
_Avoid_: cost, usage (those are the billed totals in the stats panel).

**ACP host**: gerdr itself, run by an ACP agent's command name (`cursor-acp`) in a herdr pane. It drives the agent's ACP server, writes the chat's log and tells gerdr and herdr what happens. See ADR 0002.
_Avoid_: ACP client (gerdr's chat isn't one), bridge.

**Project run**: an agent's work for a team's project, of no one feature: the retro across features (the team's feature records since the last one) or the architecture review (the whole codebase, every so many days, nudging only its owner). It writes proposals; approved, they become issues on the team's tracker or one feature.
_Avoid_: team retro, scheduled run (nothing starts on its own).

**Umbrella issue**: the issue a project run files last, labelled `gerdr-retro` or `gerdr-architecture`, assigned to whoever ran it, listing what it read and the issues it filed. The newest one says when the next run of its kind starts from or falls due.
_Avoid_: tracking issue, epic.

**Git runner**: the one module that runs gerdr's git commands (`git_ops`: `read`, `run`, `run_bytes`). It never prompts, kills a command that runs past its time limit, takes the repository's turn for a write, and says in one line why a command failed. See ADR 0003.
_Avoid_: git helper, git wrapper.

**Reach**: what a git command does, as its caller names it to the git runner: a read (asks only, takes no lock), local (writes here) or network (talks to a remote). It sets the time limit and whether the command takes the repository's turn.
_Avoid_: kind, mode.
