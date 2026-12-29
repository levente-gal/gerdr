# 0044: A new agent starts on a fresh code graph

Status: accepted.

## Context

gerdr keeps a code graph (graphify) for each folder of a feature whose project keeps one. It was brought up to date by three paths, each with rules of its own: only the graphs a feature lacked, all of them, or all of them again after the build running.

- A stage's agent started at the same moment as its graph's build, so it asked an old graph. In one AI review the graph was written 36 s into the reviewer's 44 s.
- Every start ran graphify, also when no code had changed, and also when the start was then refused. Opening a workspace ran it too.
- Build was told to run `graphify update .` before each commit, beside gerdr's own runs.
- `--force` made graphify rebuild all of it: about 25 s with nothing changed, on gerdr's own code.

## Decision

**A new stage agent starts once its feature's graphs are up to date, and graphify runs only where the code changed.**

- One function sees to it, `ensure_feature_graphs`. A feature has at most one build at a time, and whoever asks meanwhile joins it.
- **A stamp** beside each graph (`graphify-out/.gerdr_stamp`) says what it was built from: each repository's commit, the size and time of every file changed since or new, the ignore files and the build options. The same stamp means no build. A stamp that can't be made means a build.
- The stamp is of before the build. When the code changed meanwhile, the graph is built once more, and not a third time.
- It is asked for when a feature is made, when its repositories change, when Verify starts (a head start for AI review) and when a new stage agent starts. Nothing else asks.
- **The start waits as a start on another machine does**: the run is recorded at once, with its prompt and no tab (`Starting::graph`), and its page says "starting · updating the code graph". It is kept in the feature's record, so the flow daemon goes on with it after a restart, once the project's session runs.
- **A graph never keeps an agent from starting.** With graphify missing or failing, or after 2 minutes, it starts and a warning says so. The build goes on.
- An agent on another machine waits here too: its graph is copied there with the code, and graphify never runs there.
- Not waiting: a chat resumed, a line told to an agent already open, an agent held for its prompt while checks run, and the helpers (research, summary, conflicts).
- `--force` is gone: graphify 0.9 takes deleted code out of a graph without it.

## Why

- The graph is worth most in an agent's first minute, when it looks for where things are.
- The wait is short: a stamp takes milliseconds, and Verify's head start mostly covers the one build that is long.
- Reusing "starting" gives the wait its place on every page, on the desktop and the web, and refuses a second start, with no new state to keep.

## Consequences

- An agent's graph falls behind the code it writes itself. Its prompt says so.
- With the project's herdr session not running, an agent starts at once, on the graph as it is: its tab starts the session, and a wait would later do so for a project stopped meanwhile.
- Code committed as it was built from counts as changed: its commit is new. graphify then takes about 11 s on gerdr's own code to find nothing to do.
- `PROTOCOL` went to 31: `Act::RefreshGraphs` is gone.
