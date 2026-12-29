# 0045: Work waits for a setup in the feature's record

Status: accepted.

## Context

The Build agent, Verify's checks and the sandbox need what a feature's setup copies and installs. Each had a gate of its own, and four sets in memory said what waited:

- A restart of the flow daemon lost the waits, and left the setup "running" for ever in the record, which also kept the feature from moving to another machine.
- One check run again that had to wait ran all of them.
- Build on this machine started when a setup on another machine ended.
- A sandbox on this machine didn't wait, so it could start beside `npm ci` in the same folder.
- The setup of a repository that joined, once it worked, hid that the others' had failed. One that joined while a setup ran was never set up.

## Decision

**One module, `flow::stages::after_setup`, owns every wait for a setup, and the waits are in the feature's record (`Feature::setup_waits`).**

- Work asks `waits_for_setup` before it starts, naming its machine. When a setup ends, each waiting work looks at its own machine's setup again. One setup of a feature runs at a time.
- What a failed setup means:

  | Work | Asked for | The setup it waited for failed |
  |---|---|---|
  | Build | runs it again | starts: its agent can fix the cause |
  | Checks | runs it again | held until a setup works |
  | Sandbox | starts | starts, and the message says so |

- Checks keep which of them were asked for. A full run asked for meanwhile wins.
- **A setup cut off** by the daemon stopping runs again if work waits for it, else it ends as failed. The record has the command it ran on this machine (process id and start time), so what is left of it ends first: it runs in a process group of its own and outlives the daemon.
- A repository that joined is set up alone. Its setup working changes nothing of a failure of the others, nor of their never having been set up.
- Work goes on only while its project's session runs and its machine can be reached. Until then it waits.
- Waits go when the stage is left (Build, checks), and when the feature closes or moves to another machine.
- Fresh agents for fixes don't ask: Verify, before them, already needed a setup that works.

## Why

- The record is what the daemon reads back, and what every page already gets.
- Checks on a half-set-up worktree fail for the setup, not for the code, and send fixers after nothing. An agent or a user in a sandbox can see what is wrong.

## Consequences

- `PROTOCOL` went to 33: which checks wait is no longer in the run state. The record keeps version 7: an older gerdr drops the waits, no more.
- A copied file or folder gets its name once it is whole (`.gerdr-part` until then), so a setup that runs again doesn't take half an environment for one that is there.
- A setup on another machine cut off here goes on in its terminal there. The next one closes that terminal first.
