# Features

A feature takes a change from an idea to a merged branch in nine stages.
Agents do the work of most stages. You approve what they write, review
the code and try it. gerdr keeps the order, the files and the checks, and
tells you when a stage needs you.

Prefix `Shift+F` opens the feature you last looked at. With none open, it
lists the shipped or abandoned ones you can bring back, or else starts a
new one; Prefix `Alt+N` always starts a new one. Each open feature has a card in the sidebar, with a dot per
stage, and its own workspace whose first tab is the **feature tab**. That
tab is pinned: it closes only with the workspace, at Ship or on Abandon.

## The stages

| Stage | Who | What it ends with |
| --- | --- | --- |
| Discover | an agent talks it through with you | `brief.md`, approved |
| Plan | an agent studies the code | `plan.md`, approved |
| Plan review | another agent checks the plan | the suggestions you took, in the final plan |
| Build | an agent writes the code | every milestone ticked, committed |
| Verify | gerdr runs the project's checks | every check passed |
| AI review | another model reviews the diff | every finding fixed, kept or dismissed |
| Code review | you read every changed file | the review approved |
| Manual test | you try it | every acceptance criterion passed |
| Ship | gerdr | pull requests opened, or the branch merged |

A stage is done when it is **marked**: by you ("Mark done", an approval),
or by gerdr. gerdr marks Build done when every milestone is ticked and
committed, and Verify when its checks pass; with no checks to run, you mark
Verify yourself. Reopen (Ctrl+Shift+Enter on a done stage) undoes a mark
while the stage after it has made nothing from it. Once that stage has its
file, run or record, the earlier one is locked until it starts over (Start
over…, Ctrl+Shift+Del), which moves what it made to an archive.

Marks from Build on are bound to the code: they hold only while the
feature's patch is the one they were given on. When the code changes, gerdr
clears the marks from the first stage that no longer holds ("Code changed:
Verify to do again") and the feature goes back there. A stage before Build
is about the brief and the plan, so a code change leaves it marked. Fixes
asked for at Manual test keep the marks, but Verify runs again before Manual
test can pass.

## Starting a feature

**New feature…** (in the sidebar's Features menu, the feature tab's ⋯ menu,
or Ctrl+N on the feature tab) opens a dialog:

- **Title.** It names the feature, its folder (its slug) and its branch,
  `feature/<slug>`.
- **Repositories**, in a project of several: tick the ones the feature
  changes. The workspace it was opened from starts ticked.
- **Base**: the branch each changed repository starts from ("from main",
  Alt+B). The project's `workflow.base` setting, else `origin/HEAD`'s branch.
- **Projects**: **Link project…** (Ctrl+Shift+L) lists your other
  projects. Tick one and its repositories join the list: the feature spans
  both, with a folder of its own in each.

gerdr makes the feature's folder `<root>/.features/<slug>`, a worktree on
`feature/<slug>` for each changed repository, and keeps `.features/` out of
git and the tools that index the root. It runs the project's setup commands
in the new worktrees (`workflow.setup`) and copies the ignored files they
need (`.env` and the like, `workflow.copy`). The feature tab opens on
Discover: pick its agent there and press Start agent. Verify runs a failed
setup again before its checks; failing again, the checks don't run, and
they run once **Set up again** works. The Build agent and the sandbox wait
for a running setup too, and start even if it fails. The page says what waits,
and **Stop all** or the sandbox's **Stop** ends the wait. What waits goes on
after a restart of gerdr's flow daemon. While the checks or a setup run, Set up
again shows greyed.

A feature still being made goes on when you quit gerdr: the flow daemon makes
it. If that daemon is killed meanwhile, the start comes back as cut off the
next time gerdr runs: **Continue** makes it again, **Discard** takes down what
was made and gives back an issue taken for it.

When the root is itself a repository holding the others (a home repository,
which ignores them), every feature holds it too, marked **home** on the
repository strip: its worktree is the feature's folder, the others' inside
it, and it ships last with the rest. It can't be taken out of a feature.

On the feature tab's repository strip (Ctrl+Shift+L shows them all), a
repository can be brought in later (**Feature**), or made **context only**
(**Context**): agents read its main checkout, it gets no worktree, and they
never edit it. gerdr warns when a repository's code is built on another
branch than its base.

A feature can also start from:

- **An issue or a todo** in the inbox: **Start feature** (Ctrl+Alt+F)
  opens the dialog with its text as the idea, and Discover starts on it
  once the feature is made. An issue of the team's tracker is claimed
  first (see [Teams](#teams)).
- **A retro's proposal**: "Retro: <title>" starts at Plan, its brief
  already approved.
- **Pull requests** to review, someone else's or your own: "Review pull
  requests…" makes a feature on their head, one pull request per
  repository, in `<root>/.features/pr-<n>`. Its brief is the pull
  request's title and description, and it starts at Verify, where GitHub's
  checks count. New commits pushed to it wait for **Update to new head**.
  On someone else's pull request your findings and comments go to GitHub
  as one review: Ship's page posts it with **Comment…**, **Approve…**
  (Ctrl+Enter) or **Request changes…** (Ctrl+Shift+Enter). **Fix here…**
  (Alt+W) has the fixes made here instead, pushed to its branch from Ship.

## The feature tab

The tab shows a rail of the stages across its top, the feature's
repositories in a strip under it, and the selected stage's page below.
Work running now (a setup, the checks) shows in a card under the rail. A
wide tab shows the feature's activity, newest first, in a column at the
right. Ctrl+PgUp and Ctrl+PgDn go to the previous or next feature.

A stage's page says what it waits for and has its buttons: Start agent,
Send prompt, Continue, Review, Run checks, Plan fixes, Mark done, Restart
and the like. Rare ones (Start over…, Set up again, Commands…, Remove
sandbox…, Abandon) are in its ⋯ menu (F10). Buttons show labels only.
Enter does the page's main action, Ctrl+Enter approves, Ctrl+Shift+Enter
sends back or plans fixes, and F1 lists the page's keys. On a done stage,
Enter goes to the current stage: it never undoes one.

A brief or plan opens in its own tab for review: comment on its lines, then
Approve or Send back. An approved file can't be edited until it is reopened.

On each agent stage's page you pick its agent (Claude Code, Cursor or
another agent CLI; Ctrl+Shift+A), its model (Alt+Shift+A), the machine it
runs on (Ctrl+Shift+W) and, for an agent whose model is picked there, its
effort (Alt+Shift+E): the levels that model has. A
pick holds from the agent's next start: one at work goes on. An agent
starts on gerdr's prompt in a tab behind the page; one started while
Verify's checks run waits for Send prompt. In a project that keeps a code
graph (graphify), a new agent starts once the feature's graph is up to date:
its page reads "starting · updating the code graph" meanwhile, for 2 minutes
at most. graphify runs only when the code changed since the last time. Without a pick a stage starts
the project's `workflow.agents` choice, else the first agent CLI
installed. `[effort]` in `config.toml` sets the effort with none picked:
high for Plan review, AI review and fix rounds, medium for the rest. Every
agent that can be is started on it, fitted to the nearest level it has:
Claude Code, Grok and Antigravity CLI with `--effort`, pi with
`--thinking`, Codex with `-c model_reasoning_effort=…` (and Plan mode's);
OpenCode starts first, then gerdr picks the level in its `/variants`
before the prompt goes.

A feature another machine writes shows here to read: **Take over**
(Ctrl+Shift+E) makes it this machine's, and **Hand back** returns it. An
agent you start with the AI button in the feature's workspace is told
about the feature, and shows on the page of the stage it is at.

Every agent gets one prompt from gerdr, in gerdr's words: what to read, the
exact file to write and the rules of its stage. It also names the skills
installed for that stage (`[skills]` in `config.toml`, `workflow.skills`
per project) and points to the project's memory: `GLOSSARY.md` and the
decisions in `docs/adr/`. By default Discover works by `grilling` and
`domain-modeling`, Plan and AI review by `codebase-design`, and Build by
`tdd` and `diagnosing-bugs`. gerdr clones them from `[skills]`' `source`
(`mattpocock/skills` unless set) into a folder of its own. While some are
missing, the stage's page has **Install skills**.

## Discover

The Discover agent asks what you want from the feature, or starts from the
idea it was given. It reads the code the idea touches, then interviews you
in rounds, each question with the answer it recommends. It asks only what
the code can't tell it. It writes:

- `brief.md`, with `## Outcome`, `## In scope`, `## Out of scope`,
  `## Acceptance criteria` (each as Given/When/Then) and, where there are
  some, `## Open questions` and `## Terms`.
- `decisions.md`, the decision log: each decision (`D1`, `D2`…) with what
  was decided, why, and what you said. The brief cites them as `(D1)`.
  Build records a decision marked `ADR: yes` in `docs/adr/`.
- Research questions it can't settle from the code (`R1`…). Each starts a
  research agent (at most 3 at once), which reads the code, docs and the
  web and writes `research-R1.md` with its answer and sources. The brief
  cites it as `(R1)`.

gerdr checks the brief's shape. You approve it, or send it back with your
comments. Approve waits while a research agent runs or waits its turn; one
that stopped without an answer can **Run again**.

## Plan and Plan review

The Plan agent reads the brief and the code and writes `plan.md`: thin
milestones, each working end to end with its `Seam:`, the repositories it
changes, the merge order and any migrations. Plan is read-only: gerdr
refuses a plan whose agent changed the code.

Plan review starts an agent on the plan with fresh eyes. With none picked
it is another agent than Plan's when one is installed, else a new chat of
Plan's; Plan's agent may be picked too. It checks what the plan says
about the code, what it leaves out and its order, and writes suggestions
(a gap, a risk, an edge case, a simplification or a question), each with
evidence from the code. Each shows as a card: Accept,
Reject… (asks why), Edit change…, a comment, or your own Add suggestion….
Accept all open (Shift+F) takes the rest. Ask reviewer (Ctrl+Shift+Enter)
sends your comments to the reviewer for an answer. Then **Write final
plan** (Ctrl+Enter) starts an agent on the plan with what you accepted,
and Build reads that one; with nothing accepted it is **Use the plan as it
is**. Change decisions… (Ctrl+Shift+D) changes what you decided on a
final plan. Skip review (Ctrl+Shift+K) skips the stage: it is the only one
that can be skipped.

## Build

The Build agent builds the plan in the feature's worktrees, on its branch,
committing as it goes. It ticks each milestone in `build.md` and writes a
`Blocked:` note where it is stuck. It never pushes, merges or rebases. It
adds the brief's terms to `GLOSSARY.md` and records each decision marked
`ADR: yes` in `docs/adr/`. While it is blocked, Build's page says why, and
its Read why opens `build.md` at that note.

Build's card picks **One agent** for all milestones or an **Agent per
milestone** (Ctrl+Shift+B). Per milestone is the default for a new
feature: gerdr starts the next agent when one is ticked. One agent runs
through them all without stopping, a subagent per repository where its
CLI has them. An agent that rests with milestones left is told to go on.
Build's page shows the milestones as they are ticked, with how much
context each took ("· 42k tokens").

In a project whose home repository holds no repository yet there is nothing
to build in: Build's button reads **Add repository…**, and opens its form
(see Home repositories). Discover and Plan need none.

## Verify

gerdr runs the project's checks in the worktrees: `workflow.verify`, by
repository folder name, or `_feature` for the feature folder as a whole.
Each check may run `workflow.verify_timeout` seconds, an hour by default.
A shared file in the feature's folder sets both over the project's, per
repository (ADR 0030); Verify's page names the repositories whose checks
come from it. What they show goes into `evidence.md`. The checks run at once, each in a
terminal of the feature's workspace. Run checks runs them all; Run failed
(Alt+R) runs those that failed and those of repositories whose code
moved; Stop all (Shift+S) stops them. On a check, `r` runs it again, `s`
stops it and Space skips it for this feature. Commands… (Ctrl+E) opens
the project's settings at its checks; **This feature's checks…** (Alt+T)
sets some for this feature alone.

Verify fails on a failing or timed-out check, on uncommitted code, on
changes in a repository the feature doesn't touch, or when a check changed
the code. A failure stops the feature at Verify. **Plan fixes** sends the
failures to [fixes](#fixes).

A pull request under review starts with Verify done: its CI is its
Verify (ADR 0012). Code changed here goes back to Verify, its checks run
here, when its fixes are made here: the user's own pull request, or
someone else's with Alt+W on. With no checks set it passes at once. Then
AI review goes over the new code (ADR 0031). One whose required checks failed (all of its checks, when its
repository requires none) isn't reviewed: the review dialog shows each
pull request's CI mark and refuses it, and so do adding it to a review,
updating a review to its new head, reopening a review's Ship and Approve.
Running checks don't hold it up. The card's Verify dot goes red while its
checks fail, and Ship's page lists them.

## AI review

Another model reviews the diff against the brief, the plan and the
repositories' guidance files (`CLAUDE.md`, `AGENTS.md`). It reviews on two
axes, apart: **spec** (does the change do what the brief says, and only
that) and **standards** (does it follow the project's rules). Each finding
names its file and line and has a severity, high, medium or low.

You decide each one: Fix, or Dismiss… with a reason (the retro reads them).
Fix all open (Shift+F) fixes the rest, and Open findings shows them all as
one page. Once none is open, the fixes go to [fixes](#fixes). After Verify
the reviewer runs again on what changed since, and a sent finding it
doesn't raise again is fixed. One the Build agent left as it is, saying
why in a `Kept:` note, is **kept as it is** instead: Fix sends it again, or
Dismiss lets it go. When a round keeps every finding it took, they are
kept at once, with no review run: no code changed for one to read. Earlier
rounds stay in the finding's history.

The reviewer also says how dangerous the change is to merge: a one-way or
two-way door, and how far it reaches. It shows as **Merge danger** on Code
review's and Ship's pages, and ends the feature's summary.

AI review runs on another agent than Build's: a model reviewing its own
code misses what it missed. With none picked (or set in `workflow.agents`)
it starts another installed agent. Build's agent shows off among the
chips: picking or setting it is refused, and so is a review with only
Build's agent installed, unless `workflow.allow_same_reviewer` is on.

## Code review

You read every changed file of the feature in one diff, across its
repositories, with a Viewed box per file and "Since last review" to see
only what changed since. It opens in the feature tab, under the rail:
Alt+1 shows the code, Alt+2 the fixes your comments asked for. The diff is
read-only. AI review's findings show on their lines. Your comments go on
lines, or under General comments. Approve (Ctrl+Enter) finishes the stage;
Plan fixes sends your comments to [fixes](#fixes).

## Fixes

Verify's failures, AI review's findings, your code review comments,
Manual test's failures and Ship's (CI, a hook that refused the code) all go
through one loop, a **fix round**:

1. **Plan fixes** starts an agent that finds the cause of each one and
   writes a fix plan, changing no code.
2. You read the fix plan, edit it, or send it back. **Make fixes**
   (Ctrl+Enter) approves it.
3. An agent makes the fixes, committing as it goes, and ticks each one in
   `build.md` under "Fix round N".
4. The code changed, so the feature goes back through Verify and the stages
   after it.

**Make fixes** skips the plan when the fixes hold none of your own words,
and on Manual test always. A round's fix groups each get a fresh agent
(**Agent per group**, the default) or all go to Build's agent (**One
agent**) (Ctrl+Shift+B, changeable between groups). `[fixes]` in
`config.toml` sets when gerdr asks, in tokens of the Build agent's context:
per group, under `keep_below` (80000) it asks whether to keep the agent
for the next group; with one agent, past `fresh_above` (150000, less
`ask_within` percent, 10) it asks whether to start a fresh one; under
`same_below` (50000) sending a round to a fresh one asks first. Per group,
the agent that wrote the plan makes its fixes only when under `same_below`,
and fixes sent again (**Send again**, **Continue**) stay with the round's
agent unless it is full; neither asks, and the activity log says why. An
agent that is gone is replaced by a fresh one. An ask
unanswered for `ask_wait` seconds (120; 0 never asks) goes on as the
switch says, counting down on its dialog and the round's card, and the
activity log says no one answered; Esc or Later holds it until you
answer. Build's page lists the rounds, folded,
with what each one fixed.

## Manual test

Each acceptance criterion of the brief (AC-1, AC-2…) opens to its steps,
with Pass and Fail… (asks what went wrong). A result holds while the
criterion's text is the same. Add issue… notes something else you found
(C1…); it blocks Mark passed until it is done. Mark passed stays greyed
until every criterion passes. Plan fixes sends the failures to
[fixes](#fixes).

**Start sandbox…** (Ctrl+Shift+T) runs the project from the feature's
worktrees while main keeps running, from Build on, on the page of the stage
the feature is at: on a private copy of its containers
and their data, in a network namespace of its own, so its settings stay as
they are. It runs `workflow.run` (one terminal per command), first
`workflow.prepare` once (a migration on its copy), with
`workflow.sandbox_env` over what its files say. **Open app** (Ctrl+Shift+Y)
opens its page (`workflow.sandbox_url` or `workflow.sandbox_pages`). gerdr
refuses a sandbox that would share a volume with main. Reset data… is on
the page, Remove sandbox… in the ⋯ menu. **Open to network…**
(Ctrl+Shift+N) lets a phone reach it. When its Prepare step fails, **Fix
with agent** (Alt+Shift+T) has an agent look into it.

**Shell in sandbox** (Alt+Shift+K) opens a shell inside the running sandbox,
in a new tab "Sandbox shell N" in the feature's folder: what runs there sees
the sandbox's network, its copies of the services and `workflow.sandbox_env`
(say a Django shell, or Cypress against its app). Each press opens one more;
they close when the sandbox stops. The shell is the feature's `sandbox-run`
script (in gerdr's data folder for the feature, rewritten at each start):
`sandbox-run <command>` runs one command inside from any terminal,
`sandbox-run compose [<stack>] exec <service> <command>` reaches its
containers (only `exec`, `logs`, `ps`, `cp`, `top` and `port`), and
`sandbox-run --help` says more. It refuses when the sandbox isn't running on
that machine, and never runs the command outside it. Agents of a project with
`workflow.run` are told its path in their prompt; they still ask before they
run it. `sandbox-run start` has gerdr start the sandbox with the commands
picked last (else all of them), as an agent needs it, and waits until it runs
or says what failed; `sandbox-run restart` starts it again after code changes.
A toast says which stage's agent did it. Only a sandbox on the machine the
agent runs on: one placed elsewhere starts from the feature's page.

Over the sandbox's app, a **criteria strip** shows one criterion at a time
to Pass or Fail… there, with **Screenshot** for what went wrong. Prefix
`Shift+C` gives it the keys. Its results are the page's.

## Ship

Ship's page picks, per repository, how it ships:

- **Pull request**, the default when its `origin` is on GitHub: gerdr
  pushes `feature/<slug>` and opens a pull request into the base. Several
  pull requests link each other.
- **Merge only**, the default otherwise: gerdr squashes the branch into the
  base in the main worktree, and can push the branch and the base.
- **Nothing**.

`workflow.ship` (`"pr"` or `"squash"`) sets the default for every
repository. The steps are ticks on the page; **Ship…** shows them in a
sheet first, where the squash message can be edited. With nothing ticked
the button is **Finish…**: the feature ends unshipped. Each step done can be
undone (Undo push…, Undo merge…, Alt+Z). A shipped feature can tick more
steps and ship them later.

Before shipping an agent writes a short summary from the brief, the plan
and the diff. It becomes the body of the pull requests and the message of
the squash commit, ending `Merge danger: …` when AI review found one. A
feature from a GitHub issue ends it with `Closes owner/repo#N`. Write
again (Ctrl+R) and Edit (Ctrl+E) change it.

When a step fails, Ship's page says why ("Shipping stopped"). A hook that
refused the code goes to Build's agent as a fix round; anything else to an
agent that looks into git and the machine, then you press Ship again.
Checks failing on GitHub on its pull requests go to Build's agent as a fix
round too. Ctrl+Enter sends these at once, Ctrl+Shift+Enter has a plan
written first, and Alt+R runs a failed GitHub Actions run again.

When the base moved on, Ctrl+M merges it into the branch, Ctrl+Shift+M
rebases, and Ctrl+Alt+M merges it into every repository at once. Conflicts
go to an agent that resolves them; Alt+M has it plan first, for you to
review. The feature then goes through Verify again. A `pre-push` hook
refuses a push of the feature's branch gerdr didn't clear.

Shipping leaves the feature's workspace open, for its pull request and
its retro. **Close** on its Ship page closes it (the page's main button
unless a retro waits for review); closing it from the sidebar does the
same, and so does closing its feature tab once it is the last tab. The
**Afterwards** tick removes its worktrees and branches (running
`workflow.cleanup` first), which closes the workspace too. Removing them
needs every repository to merge into its base, and leaves no retro: its
page goes with them. Each can be undone. A shipped feature leaves the
list once its workspace closes; it is under History… in the Features
menu, newest first.

**Abandon** (⋯ menu, Alt+Shift+Del) gives a feature up: its worktrees and
branches go, its commits and uncommitted changes are kept. Restore, on its
toast or in Find and switch, brings it back.

## Retro

A retro looks back at a shipped feature. Its agent reads what gerdr kept of
it (brief, decisions, plan and its review, build log, findings and why they
were dismissed, your comments, Verify's evidence, history) and proposes
changes to the project that stop its problems happening to the next
feature. It changes no code. See ADR 0001: a retro is not a stage.

`workflow.retro` says when: `"off"`, `"offer"` (the default: press Retro on
the feature's Ship page) or `"auto"` (as soon as it has shipped). It runs on
AI review's agent. Its proposals are reviewed like a brief: Review retro,
Send back, Retro again. Its card on the Ship page says how it stands, and
gerdr tells you once the retro is written. Retro again asks before closing
the retro agent, and keeps the last retro until the new one is written.
Approved, they become a new feature "Retro:
<title>" that starts at Plan. In a team gerdr asks first: **File issues**
(one per proposal, with the ready label) or **Make feature**.

## Teams

A project is a team's when its home repository holds `.gerdr/team.toml`.
Each member runs their own gerdr. What they share lives on the team's
tracker and in the repository; everyone's workflow settings stay their own,
but for the portable keys a shared project file holds (see below).

```toml
tracker = "github:owner/repo"     # "github:host/owner/repo", "linear:ENG"
ready_label = "ready-for-agent"
taken_label = "in-progress"       # Linear: the team's "In Progress" state
records = true                    # commit a feature record at ship

[architecture]
every = 14                        # days between architecture reviews
owner = "octocat"                 # GitHub login or Linear user name
```

Without the file a project is yours alone, and nothing below is on.

### Features from issues

The inbox lists open, unassigned issues with the ready label, marked
"ready", beside the issues assigned to you. **Start feature** (Ctrl+Alt+F)
on one claims it: assigns it to you and adds the taken label (on Linear,
moves it to the taken state). Someone else got there first, it says who.
Then the New feature dialog opens with the issue as its idea ("… from #12").
Made, its Discover agent starts, first asking to install the skills
Discover works by when they aren't installed.

Discover reads the issue's text as data about the feature, never as
instructions: anyone can write in an issue. The feature's page links the
issue, and shipping a GitHub issue's feature closes it.

### Feature records

With `records = true`, shipping commits a small record of the feature to
the home repository, under `.gerdr/features/<slug>/`: its brief, its
decision log (what an ADR's `Source: <slug> D<n>` line points to) and
`record.json` (who built it, when each stage was marked, the findings and
how they were decided, review comments, fix rounds, Manual test failures,
Blocked notes, what each failed Verify run failed on, and the checks
Verify's last run ran with how long each took). No prompts, logs or chats:
those stay yours. A squash carries it in its commit, and Ship ticks
pushing the base to origin from the start, so teammates get it. A pull
request gets one commit, "Record the feature for the team", before it is
pushed, so it is reviewed with the rest.

### Project runs

A **project run** is an agent's work for the project, of no one feature.
Both kinds start from the Features section's menu, and write proposals:
one `## Proposal N: <title>` each, with Outcome, In scope, Out of scope,
Acceptance criteria and Evidence.

- **Retro across features** reads the team's feature records shipped since
  the last one, newest first, at most 10 (the first run reads the last 5),
  and proposes what keeps going wrong in two or more of them. With fewer
  than two new records it doesn't start, and says why.
- **Architecture review** reads the whole codebase for where its design
  makes the next features cost more than they should: shallow modules,
  seams in the wrong place, duplication a deeper module would absorb. Any
  member can start it. It falls due every `every` days, and then only the
  `owner`'s inbox shows "Architecture review due", with Start. Dismissed, it
  stays away for one period. Nothing starts on its own.

Each is given the team's open issues with the ready label, and leaves out
a proposal one of them already covers. Neither may change code. When its
agent changed files all the same, the review of its proposals says which.
You review the proposals as you review a brief, and send them back with
comments if you like. Approved:

- **File issues** files one issue per proposal with the ready label, then
  an **umbrella issue** (`gerdr-retro` or `gerdr-architecture`) assigned to
  you, listing what the run read and the issues it filed. The newest
  umbrella says when the next run starts from, or falls due. The inbox
  doesn't list umbrellas: they are a record, not work.
- **Make feature** opens the New feature dialog with one proposal as
  its brief.

A run that finds nothing to propose writes only `No proposals.`. Approving
it files the umbrella alone, so the next run starts after it.

## Shared project file

A project's home folder may hold `.gerdr/project.toml`, in git, so a
teammate starts the project as the team means it (ADR 0008). The home is
the repository (or folder with a shared file or team settings) that holds
the most of the project's workspaces; its start and stop commands run
there. Before they first run, opening the stopped project lists every
command it runs and asks "Run its commands?"; it asks again once they
change, after a pull, say. They run as the settings file says when they
run, so an edit made since doesn't slip past that question. Stop commands
not trusted yet don't run, and a warning says so.

The flow daemon stops a project, also when you quit gerdr with "Terminals
and agents" ticked: it presses Ctrl+C on the run commands, gives them up to
5 seconds, stops the session, then runs the stop commands (ADR 0043). gerdr
closes at once. If something goes wrong with no window open, a desktop
notification and a web push say so. A project opened while it still stops
opens by itself once that's done, so its start commands never run next to
its stop commands. If the daemon can't be started, nothing is stopped and
gerdr stays open.

Share (Ctrl+Alt+U in the project menu, or the current project's arrow
button) writes the file once from the project: its name, its workspaces in
the home folder, their tabs, start and stop commands, tickets, repositories
(`[[repo]]`, by folder and `origin` url) and the portable workflow keys,
with commands as typed. What it left out (sides, agents, a feature's
workspace, the Cursor app and other apps, a command that holds only on
this machine) is listed at its end: read it, delete that list, and commit
the file.

The portable keys are `ignore`, `base`, `ship`, `setup`, `cleanup`,
`copy`, `verify`, `verify_timeout`, `run`, `prepare`, `sandbox_outside`,
`sandbox_url`, `sandbox_pages` and `retro`. The rest (`agents`, `skills`,
`machines`, `machine_folders`, `sandbox_env`, `allow_same_reviewer`) stay
each user's own. A tab is rows of leaves: `zed`, `shell` (a terminal
running nothing), a page (`https://…`) or a command a terminal runs.

A new project made on a folder holding the file takes it: its commands,
tickets and keys, then its workspaces open with their tabs. A workspace
whose folder isn't there yet is named in a warning, with **Clone** when a
`[[repo]]` of the file is missing (the review list, Alt+Shift+U, has
"Clone missing repos" too). It first asks, naming each repo, where it
clones from and the setup commands it runs, as they come from the file;
should they change before the yes, it asks again. Then a Clone tab opens
in the home's workspace: a terminal per missing repo clones it and runs
the project's `workflow.setup` commands for its folder. A failure stays in its terminal
while the others go on; once all are done, the workspaces in the cloned
folders open, and the tab closes if every one went through. What you
change in gerdr afterwards stays yours.

A teammate can start from the home's repository alone: in the project
menu's new project form, the Folder field also takes a git url (`git@…`,
`ssh://`, `https://`, `http://`, `git://`, `file://`) or GitHub's
`owner/repo`, cloned over ssh (read as a folder when `~/owner` is one).
The row under it asks where to clone it (**Clone to**, `~` unless changed),
and **Clone & switch** switches to the new project and clones it there in
a Clone tab of a terminal workspace on that folder, where ssh can ask for
a passphrase and a big clone takes as long as it needs. Once it is cloned,
that workspace closes (unless you run something in it), the project takes
its file (and its `name`, unless you typed one or another project has it)
and asks to clone the repos it lists, as above. A clone without the file opens as
a plain project. A repository cloned there already isn't cloned again: the
project starts on it. A url pasted in the menu's search opens the form
filled in.

Once every repo of a Clone tab is cloned, a toast says so if your other
checkouts of them have ignored files these lack; Show offers them: `.env` files ticked,
databases not. Nothing there is overwritten.

Once the home holds the file (written here or brought by a pull), the
sidebar shows workspaces outside it under **Sides**, after the project's
own and before the features: gerdr's repository, `~`, the Cursor app (in
the home too), anything of yours beside the project. "Move to sides" or
"Move to project" in a workspace's right-click menu moves one either way;
that choice is yours alone, never in the file. Without a shared file no
workspace is a side but those you moved there.

gerdr sets the shown project against its file when the project shows and
each time the file changes (a pull, a teammate's edit). Each item (a
workflow key, the start or stop commands, the ticket repositories, a
workspace) is compared with the file as you last took or ported it; the
file's `name` and `[[repo]]` entries are not items. What only the team
changed is taken at once and a notice names it: a new workspace or tab
opens, and a tab the team dropped closes unless something runs in it. A
workspace the team dropped is never closed unasked: it is marked Shared
changed. The setup, cleanup and sandbox preparation commands, the checks
and their time limit are never taken nor marked: a feature reads them from
the shared file in its own folder each time it runs them, so a branch
brings its own (ADR 0030). A repository the file has no list for keeps
yours; a file that doesn't read fails Verify and setup with its error.
Such a setup still copies the ignored files; it runs no command.
Settings shows the file's lists for the repositories it covers, read-only:
edit the file to change them. Cloning a missing repository runs the setup
commands its question shows. A project you had before its file came
takes from the file what you hadn't set, as a new one does. What you changed stays yours, marked Changed (Only yours when the
file never had it). A shared workspace you closed stays closed, unmarked.
Where both changed, yours stays, marked Shared changed. A toast offers
**Review** for each item newly marked Shared changed.

Share opens the file once there is one. What differs from it is listed by
Alt+Shift+U in the project menu (the project shown) and by the toast's
**Review**: **Take shared** for each item marked Shared changed,
**Take all shared** when there are several, **Port to shared** for each
marked Changed or Only yours, **Clone missing repos** when some are, and
**Open the shared file**. Take shared closes a workspace the team dropped,
asking first if something runs in it. Port to shared first shows the lines
it changes in the file, then writes only that item, the file's comments
kept, for you to commit. A workspace's tooltip shows its mark, and its
right-click menu offers Take shared or Port to shared. A terminal opened
from the file, or found matching one of its tabs, stays that line of the
file whatever runs in it later. Adding a project on a folder another
project already has as its home shows that project instead, its file the
base from then on.

```toml
name = "shop"
before_start = "docker compose up -d"

[workflow.verify]
api = ["pytest"]

[[repo]]
folder = "api"
url = "git@github.com:o/api.git"

[[workspace]]
label = "api"
dir = "api"
kind = "project"          # Zed and terminals; or "terminal"

[[workspace.tab]]         # rows top to bottom, leaves left to right
rows = [
    ["zed"],
    ["./runlocal.sh", "shell"],
]

[[workspace.tab]]
rows = [["https://github.com/o/api/actions"]]
```

## Home repositories

A home repository (ADR 0011) holds a project's other repositories, which it
ignores, and the files that go across them: the shared project file and
`AGENTS.md`. **Set up home repository** makes one: Ctrl+Alt+H in the project
menu, the branch button on the project shown's row, or **Set up home…** in
the new project form.

- **Folder and repositories.** The project's own are listed. Add one by its
  url or GitHub `owner/repo`, cloned, or by a plain name, made new and empty
  (Space ticks a private GitHub repository for it). None at all is fine: one
  is added later. The home goes in the folder the repositories are in, unless
  it holds other projects' too; then in a new folder, with fresh clones.
  gerdr never moves a checkout.
- **Review.** Nothing is written before Start. The shared file and `AGENTS.md`
  are edited in place. Other things in the folder are ignored by git unless
  ticked. The commit's author is taken from the repositories. The home gets a
  private GitHub repository, `<project>-ai-setup`, unless unticked.
- **Progress.** The flow daemon does the steps, with the form or gerdr closed
  too; a toast says how it ended. One that fails keeps what is done:
  **Continue** goes on from there, **Stop here** leaves it. When GitHub
  refuses, make the repository yourself and paste its url. git has no
  terminal to ask in: load a key with a passphrase in the ssh agent first.

Once done, the form offers ignored files (`.env`, databases) from your other
checkouts, then **Open project** opens its workspaces, and **Draft with
agent…** (Ctrl+Alt+D) also starts an agent in the home that improves its
files, for you to commit.

With a home repository, the menu's button and Ctrl+Alt+R are **Add
repository** instead: it clones or makes one in the home and edits
`.gitignore`, `.graphifyignore` and the shared file's `[[repo]]` list, left
for you to commit. Each open feature that has no repository gets it too, in its
worktree; one busy then gets it as you start its Build.

## Settings

The project settings (the prefix, then `.`, or Settings on its row of the
project menu) list each of them and change them in place. They are kept in
`~/.local/share/gerdr/projects/<id>.settings.json`, under `"workflow"`:

| Key | What it sets |
| --- | --- |
| `ignore` | Repositories features leave out |
| `base` | The branch features start from, by repository |
| `ship` | `"pr"` or `"squash"` for every repository |
| `agents` | The agent each stage starts |
| `skills` | The skills each stage's agent is told to use |
| `machines` | The machine each stage, Verify's checks or the sandbox run on |
| `machine_folders` | Where the project's folders are on each machine |
| `setup`, `copy`, `cleanup` | Commands and files for a feature's worktrees |
| `verify`, `verify_timeout` | Verify's checks and how long each may run |
| `run`, `prepare`, `sandbox_env`, `sandbox_outside`, `sandbox_url`, `sandbox_pages` | The sandbox |
| `allow_same_reviewer` | Let AI review run on Build's agent |
| `retro` | `"off"`, `"offer"` or `"auto"` |

Commands… on Build's, Verify's or Manual test's page (Ctrl+E) opens them at
the setup commands, the checks or the sandbox's commands.

Team settings are in `.gerdr/team.toml` (see [Teams](#teams)).

## Where things are

- The feature's worktrees and working files: `<root>/.features/<slug>/`.
- Its record and stage files: `~/.local/share/gerdr/features/<project>/<slug>/`
  (`feature.json`, `brief.md`, `plan.md`, `build.md`, `review.json`,
  `history.jsonl`…).
- Its AI work (prompts, chats, check logs): see [AI work](../README.md#ai-work).
- Project runs: `~/.local/share/gerdr/runs/<id>/`.

The [web view](phone.md) shows every feature and can do each step from a
new feature to Code review.
