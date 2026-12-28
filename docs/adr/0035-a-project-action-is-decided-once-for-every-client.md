# 0035: A project action is decided once for every client

Status: accepted. Who stops a project: amended by ADR 0043.

## Context

The window and the web view each decided on their own what pressing an action on a project does: when to ask whether to trust its commands, when Stop project or Forget is refused, what the question says, what a yes covers. Every fix to the trust question landed twice, and the two had drifted apart. The window restarted run commands without asking and let the daemon refuse them. It forgot a stopped project without asking, even while another gerdr window showed it or its repositories were being cloned. The web view stopped a project that wasn't running, and accepted another project's name.

## Decision

- **`projects::press`** decides opening, starting and restarting a project's commands (the trust question), Stop project, Forget and Rename. It returns a **project press plan**: refused and why, a question to ask first, or go (trusting the commands first when the question listed them).
- The plan does no I/O. A client fills `Sees` with what it sees of the project: whether its commands were trusted, whether its session runs, whether another gerdr window shows it, whether it is being cloned, whether its file changed outside gerdr, why its settings file doesn't read. Each action gets the rest as arguments, such as the apps the project keeps running or its unfinished features.
- A question carries `seen`, the `trust::digest` of what it showed. A yes presses the action again with it, and what changed since asks again. The window's `Then::Project` and the web view's `with: { seen }` both do that.
- The clients only carry the plan out. The window does it with its dialogs and toasts, the web view with the JSON its pages read. A new project action, or a new reason to refuse one, goes in `projects::press`, never in one client alone.
- Who does the work:
  - The window runs a project's start commands itself before it asks the daemon to start its run commands (ADR 0025, 2026-12-15 amendment).
  - The flow daemon stops a project and runs its stop commands, for the window and the web view alike (`Ask::StopProject`, ADR 0043).
  - Only the window stops the apps a project keeps running, so only it can forget a project that runs, by stopping it first. The web view refuses that.
- What each client says once an action is done stays its own.
- Not in the plan yet: cloning a shared file's missing repositories, Port, Take shared and Share, and changing a setting. Each client still decides those itself. (Amended 2026-12-20: they are in it now; see below.)

## Why

- A rule fixed once is fixed in both clients, and the clients can't drift apart again.
- The rules are plain functions of data, so their tests need no compositor, browser, herdr or daemon.

## Consequences

- The window's project questions are no longer `Then` variants of their own: `TrustStart`, `TrustRuns`, `StopProject` and `ForgetProject` went into `Then::Project`.
- `Sees` grows a field when a rule needs another fact. Every client then has to fill it.

### Group B in the plan too (2026-12-20)

- `projects::press` also decides cloning a shared file's missing repositories (`clone`), Port (`port`), Take shared (`take`) and Share (`share`). The words that every client says go there too: `unsaved`, `wrote`, `NO_SHARED`, `TAB_CLONING`.
- Port's question carries a digest of what porting writes, and a yes to anything else is refused with `CHANGED`. Clone's question carries `clones::digest`, and a yes to anything else asks again.
- Take refuses to open or close panes where the client can't: the web view always, the window for any project it doesn't show. The web view gets Take all too.
- Each clone script notes its process id, so a client sees a clone running in another client (`clones::in_tab`). `Sees::cloning` covers both clients.
- A settings change is said only once the flow daemon has saved it, on both clients (ADR 0036).
