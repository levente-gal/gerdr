# 0013: The flow daemon is the one writer of features

Partly replaced by ADR 0015: there is no `Put`, and the daemon ends when idle.

## Context

Each gerdr read every feature from disk once, at start and when its projects were read again, then kept its own copy in memory and wrote `feature.json` whenever it changed. Two gerdrs, or a gerdr and another client, each wrote from their own copy: the last save won, and what the other had saved was lost without a word (see the stale-copies note). Keeping a copy per client and merging new fields into it was ruled out: every field added would need merge code, and every merge is another way to fail. So was stopping one side while the other runs.

## Decision

A separate process, the flow daemon (`gerdr --flow`), is the one writer of feature records. One runs per user, on `flow.sock` in gerdr's runtime folder (`$XDG_RUNTIME_DIR/gerdr`), under a lock (`flow.lock`). A gerdr starts it when none answers, and it keeps running after that gerdr quits.

- The wire is JSON, a message a line (`flow::Request`, `flow::Reply`), tagged outside (`{"put": {…}}`). Every connection starts with `Hello`; a daemon speaking another `PROTOCOL`, or of another build of gerdr (`flow::build`: the binary's size and time), is told to `Quit` and a new one is started. A daemon outlives the gerdr that started it, and an old build would drop the fields it doesn't know from every record it saves. So `Hello` and `Quit` never change shape, but for new fields with a default.
- The daemon holds each feature whole, history and review rounds too, at a `Version`: its start (`boot`) and a count of its changes.
- `Load` reads a project's features from disk again and answers them; gerdr does it at start and when the projects are read again (reload, rename), in place of reading the store itself.
- `Subscribe` names the projects a gerdr shows; every change to one of their features is sent whole (`Changed`) to every gerdr subscribed to that project.
- `save_feature`, and the three saves of the commands dialog, send the record whole (`Put`) with the version it was changed from, and wait for the answer up to 500 ms:
  - Taken: the daemon has saved it and sent it on; gerdr takes the new version.
  - Stale: someone else changed it first; gerdr takes the daemon's record in place of its own and says "Changed elsewhere: <title>".
  - No answer: gerdr says "Flow not running", with Restart. Nothing is saved meanwhile, and gerdr never writes the record itself. Restart starts a daemon, takes its versions without its records, and saves again what wasn't taken.

## Why

- One writer: no save can go over another made since, without anyone told.
- Whole records, not changes: a field added to `Feature` needs no code in the daemon, the wire or the merge, because there is no merge.
- A process of its own outlives any one gerdr, so the next to start finds the records as they are, not as a quit gerdr last had them.

## Consequences

- The flow itself (the agent watch, stage starts, fix rounds, Ship) still ran in gerdr: two gerdrs showing one feature both drove it. ADR 0014 moves it into the daemon.
- Features starting (`starting`) are only in the gerdr that starts them.
- The phone view still reads the records from disk; the daemon's writes are what it reads.
- `machines::lease` still writes records itself when a feature moves between machines; a `Load` picks those up.
- `Loaded` carries what the daemon's read found: the feature files it couldn't load (shown in gerdr's problems) and how many records it moved to the new format (told once).
- What a record never saves (`#[serde(skip)]`) is carried over from this gerdr's copy when a record from the daemon replaces it (`Feature::keep_unsaved`). A new field of that kind must be added there.
- Every save waits on a socket round trip, and every change is sent to every gerdr whole.
