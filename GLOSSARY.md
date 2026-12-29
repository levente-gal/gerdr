# Glossary

**Feature**: one change taken from an idea to a merged branch through the nine stages, in its own folder (`<root>/.features/<slug>`), branch (`feature/<slug>`) and workspace. See `docs/features.md`.
_Avoid_: task, ticket, story (an issue on the tracker is what a feature can start from).

**Starting**: a feature being made: its workspace and page show at once and list the steps of its start (read the issue, wait for git, make worktrees) with marks and times, then the page turns into the feature's own where it shows. A file keeps it until its worktrees are made (`start_files`): one the flow daemon was killed in the middle of comes back **cut off**, offering Continue and Discard. Stop and Discard take down what was made and give back an issue taken for it.
_Avoid_: creating, pending feature.

**Stage**: one of a feature's nine steps, in order: Discover, Plan, Plan review, Build, Verify, AI review, Code review, Manual test, Ship.
_Avoid_: step, phase (a phase is a stage run's), gate (a gate is an inbox item for a stage that waits on you).

**Review** (of a pull request): a feature of kind `PrReview`, reviewing pull requests on GitHub. Its author did Discover to Build and its CI is its Verify, so its review starts at AI review and goes through Code review, Manual test and Ship (ADR 0012). Code changed here goes back to Verify, run here, when its fixes are made here (ADR 0031).
_Avoid_: PR feature.

**Own repository** (of a review): a repository added to a review that no pull request under review is in. Ship ships it as a feature's repository: pushed under the first pull request's head branch, with a pull request of its own or a squash, its base taken in, its summary its pull request's body (ADR 0032). The review's pull requests still go by the review: pushed fixes, a comment or an approval, Finish.
_Avoid_: extra repository, other repository.

**Required checks**: the checks of a pull request its repository requires before a merge, or all of its checks when it requires none (`pr::required_ci`). A review is refused, and can't approve, while one failed.
_Avoid_: CI status (the card's mark counts every check).

**GitHub state**: everything gerdr shows of GitHub for a project: the CI card of each repository, its features' pull requests and base CI, open pull requests, the inbox's issues, and a problem per repository. The flow daemon owns it and sends it whole to every client showing the project (ADR 0033).
_Avoid_: CI cache, GitHub status.

**GitHub round**: one read of a project's GitHub state by the flow daemon: every 60 s for a shown project, at once after gerdr pushes or writes to GitHub, or when a client asks (ADR 0033).
_Avoid_: refresh, poll (the round is what a refresh starts).

**Shown project**: a project a client shows now and has said so (`Request::Showing`): the one each window shows, the ones with an open web page. Its GitHub state is read in rounds. Not the projects a client is subscribed to (the web subscribes to every one).
_Avoid_: watched project (watching is agents', see **Watching**).

**Mark**: a stage marked done, with when and by whom. From Build on it is bound to the code: it holds only while the feature's patch is the one it was given on.
_Avoid_: tick (a tick is a milestone's or a fix's box in `build.md`), approval (one way a stage is marked).

**Brief**: what Discover agrees with the user, `brief.md`: Outcome, In scope, Out of scope, Acceptance criteria, Open questions, Terms. Every later stage reads it.
_Avoid_: spec, PRD, requirements.

**Decision log**: `decisions.md`, Discover's record of what was decided (`D1`…), why, and what the user said. The brief cites it as `(D1)`.
_Avoid_: ADR (that is the project's own, in `docs/adr/`).

**Code graph**: what graphify keeps of a feature folder's code (`graphify-out/graph.json`), for its agents to ask. Only in projects that keep one. gerdr brings it up to date before a new agent starts, when the code changed (its **stamp** says so, ADR 0044).
_Avoid_: index, knowledge graph.

**Stage pick**: the agent, model, effort or machine a stage runs with, picked on its page and saved on the feature. A model or effort is kept per agent (`PickKind`).
_Avoid_: stage setting (settings are gerdr's own).

**Effort level**: how hard an agent reasons, under one set of names for every agent: none, minimal, low, medium, high, xhigh, max, ultra (`effort::LEVELS`). Each integration says which levels its agent has on a model (`Integration::efforts`) and spells them in its own words (`effort_word`: pi's `off`, `extra-high`). A level an agent lacks is fitted to its nearest, the higher on a tie (`effort::fit`), so no agent is told one it doesn't take.

**Stage run**: one run of a stage's agent, kept in the feature record: its agent, model, pane, prompt and phase. A fresh agent makes run 2.
_Avoid_: job, session (a session is an agent's chat).

**Phase**: what a stage run waits for: its prompt sent (Prompt), its agent's work (Work), the user at its gate (Gate), the user after a Build milestone (Milestone) or a way past a Build block (Blocked). Changed only by `feature::run`. See ADR 0004.
_Avoid_: state, status (an agent's status is what herdr says of its pane).

**Next**: what a stage's button offers for its run, and what pressing it does, from the run's phase, whether its agent is there, the stage's lock and whether its chat resumes: send the prompt, continue, open the file or why Build is blocked, show the agent, resume its chat or start one; nothing while its agent starts on, or can't be reached on, another machine. The page and the press both ask it. See ADR 0004.
_Avoid_: action (a row's action is any outcome, of any row).

**Outcome facts**: what gerdr knows of a panel outcome (`PanelOutcome`, what a feature page's button or key does) beside what it does: its key hint's words, whether Verify's page offers it while the checks go, and how the phone may press it (not at all, after a confirm, at once, or after asking for text). One match in `features::outcome_facts` names every outcome, so a new one does not build until its facts are written.
_Avoid_: action table, outcome flags.

**Press plan**: what a press of a feature page's outcome does, decided once for every client (`features::press`): refused and why, commands to send, a question to ask first (red when it loses something), the Ship sheet, pull requests' checks to read first, or the client's own (`Here`: what shows or opens something, only a desktop's). A client says what it sees that the flow view doesn't (`Sees`: an agent at work in its tab, a draft open, what runs in the workspace) and carries the plan out: the desktop with its dialogs, a browser with its sheets.

**Project press plan**: what pressing an action on a project does, decided once for every client (`projects::press`, ADR 0035): opening or starting it (the trust question), restarting its run commands, Stop project, Forget and Rename. It says refused and why, a question to ask first, or go, trusting its commands first when the question listed them. A client says what it sees (`Sees`: commands trusted, its session running, another gerdr window showing it, being stopped, cloning, its file changed outside gerdr, its settings file unreadable) and carries the plan out. A yes presses again with the question's `seen`, so what changed since asks again.
_Avoid_: project plan (the Plan stage, a fix plan).

**Opening**: one opening of a project in a window: what opens in it once it shows (folders, a linked feature, an agent's draft of its home, a clone) and what the questions on the way said. It moves into whatever waits: the switch dialog, the trust question, its start commands, the project still being stopped; a second one pressed while it waits for either of the last two joins it. Each next step is decided once (`projects::opening`, `Opening::next`) and `Gerdr::open` is the one way in.
_Avoid_: switch (the dialog asking what to stop of the project left), pending project.

**Code check**: gerdr reading a feature's code once a Plan, Build, AI review or Plan review agent rests with its file written, to take the file or refuse it: Plan and the reviews may only read the code, and Build must have committed every milestone. A refusal is said once until its reason changes, and the code is read again every 10 s. Owned by `features::stages::code_check`.
_Avoid_: file check, verify (Verify runs the project's checks).

**Agent watch**: what gerdr makes over time of an agent it gave work, from what herdr shows of its pane: whether it worked, since when it rests, whether its pane is gone (only after 10 s), how often it was told again. One watch per stage run, keyed by feature and stage, and one per retro agent, keyed by feature and its run. A fix round's work (plan the fixes, make them) starts Build's over, and so does the round's end. Each work judges what the watch sees by its own rules. Owned by `feature::watch`. See ADR 0006.
_Avoid_: monitor, poll (it is told what herdr says; it reads nothing itself).

**Agent pane**: the herdr pane a stage agent runs in: here, or on another machine, which a run keeps as `<machine id>/<pane>`. What is asked of it (is it there, type to it, close it) goes by where it is, in one place: `AgentPane` in the flow engine (`flow::agent_pane`). Links to other machines are the flow daemon's; clients only read how a pane stands, from the mirror (ADR 0016).
_Avoid_: agent tab (a tab here may hold other panes), remote pane.

**Stage flow**: a stage's `impl Engine` half, what the flow daemon does for it: start and watch its agent, take its file, write its record. It lives in `src/flow/stages/<stage>.rs` (Ship's in `flow/shipping`, a review's pull requests in `flow/pr`); the stage's types, page and desktop code stay in `src/features/stages/<stage>.rs` (ADR 0034).

**Watching**: the one place that holds every watched agent and tab of a project: each stage run's Agent watch, each fix round's, each retro agent's, the conflicts agent's, each research agent's, and the tabs of own agents and of runs no agent watch looks at (gone only once they stay gone). Each tick it looks at them kind by kind, in a fixed order, and says what each calls for (`Call`); the flow does it. Owned by `flow::watching`. See ADR 0006.
_Avoid_: watcher, monitor.

**Setup wait**: work of a feature that starts once its setup ends: its Build agent, Verify's checks (those asked for), its sandbox, or the setup of a repository that joined meanwhile. Kept in the feature's record, so it goes on after the flow daemon restarts. A failed setup lets Build and the sandbox start and **holds** the checks until a setup works. Owned by `flow::stages::after_setup`. ADR 0045.
_Avoid_: pending build, blocked verify.

**Fix round**: one pass of fixes: an agent plans them (the fix plan, which the user approves; Make fixes skips it), the agent makes them and ticks each one, and the feature goes back through Verify. Verify's failures, AI review's findings, code review comments, Manual test's failures and Ship's all go through it. It keeps one state: its agent plans (or is stalled), its plan is ready, or its fixes are being made (its agent at work, the user asked who makes the next group, or stopped with fixes left). Owned by `feature::fix_round`. ADR 0042.
_Avoid_: rework, iteration.

**Fix request**: what a stage asks to have fixed, and what the round takes from it: Verify's failures, AI review's findings, Code review's comments, Manual test's failures, or Ship's problem. It starts a fix round, or is refused with nothing changed. Owned by `flow::stages::fix_request`. ADR 0041.
_Avoid_: send back (a stage's file goes back to its agent), fix input.

**Fix group**: the fixes of a fix round its agent is given at once, as the plan's `## Groups` section lists them (3 at a time in order without one). The next group goes only once these are ticked, as the fix switch says (per-group agents or one agent); the user is asked first only when the other may be better, and the ask has an ask fallback. Owned by `feature::fix_round`.
**Per-group agents**: the fix switch's default (`Feature::fresh_fixes`, "Agent per group"): each fix round and each fix group of it gets a fresh Build agent. Its other side, "One agent", gives every group to the Build agent open. Between groups gerdr asks to keep a small agent (under `[fixes] keep_below`), or, with one agent, to start a fresh one for a full one (`ask_within` of `fresh_above`). ADR 0040.
**Fix agent choice**: who takes a round's fixes each time they go to an agent (a round starts, its plan is approved, its fixes go again, the next group): the agent there, a fresh one, or the user is asked, and the words saying why. It goes by the fix switch, the agent there and its context, and `[fixes]`. Owned by `feature::fix_round::choice`. ADR 0040.
_Avoid_: agent pick (the CLI and model picked for a stage).
**Ask fallback**: what an ask of which agent makes the fixes does unanswered for `[fixes] ask_wait` seconds (120, 0 never asks): it goes on as the fix switch says then, counting down where it shows. Esc (Later on the web) holds it: it waits for the user. Group asks time out in the flow daemon (`GroupAsk::due`); round-start asks in the client showing them (`AskUser::fallback`). ADR 0040.
_Avoid_: batch, chunk.

**Sandbox**: the project run from a feature's worktrees, from Build on, for its agents and Manual test, on a private copy of its containers and data, in a network namespace of its own, while main keeps running.
_Avoid_: preview, staging, test environment.

**Proposal**: one `## Proposal N: <title>` section of a retro or a project run, with Outcome, In scope, Out of scope, Acceptance criteria and Evidence. Approved, it becomes an issue or a feature.
_Avoid_: suggestion (that is Plan review's), finding (that is AI review's).

**Filing**: what became of a retro's or a project run's proposals so far: the issues they were filed as, the umbrella issue, the features made. Filing stops at the first issue that fails; approved again, it files only the rest, then a run's umbrella issue if it is missing (`feature::filing`).
_Avoid_: filed state, approval state.

**Filing progress**: how far a retro's or a project run's filing has gone. Open: nothing filed or made a feature yet. Partly: some of it filed or made features. All: Approve has nothing left to do. Read from the filing on disk and the proposals' text. An agent writing the proposals again is not a filing progress (`filing::Progress`).
_Avoid_: locked, all made.

**Feature record**: what a team's feature leaves in its home repository at ship, under `.gerdr/features/<slug>/`: its brief, its decision log and `record.json`. The retro across features reads them. No prompts, logs or chats.
_Avoid_: feature log, history (that is `history.jsonl`, kept by each gerdr).

**Team settings**: `.gerdr/team.toml` in a project's home repository: its tracker, the ready and taken labels, feature records, the architecture review's period and owner. Its presence makes a project a team's.
_Avoid_: team config, workflow settings (those are each user's, but for the portable keys the shared project file holds).

**Home folder**: the folder a project's start and stop commands run in, and where its shared project file is: the repository (or folder with a shared file or team settings) holding the most of its workspaces, else the folder they all share. Its team settings, and those of a feature under it, are the nearest `team.toml` from that folder up. Decided in `projects::home`. See ADR 0008.

**Home repository**: a repository holding a project's other repositories, which it ignores (ao-app). It is a root's `home`, not one of its repositories: every feature holds it, on the feature's branch, and its worktree is the feature folder, the others' worktrees inside it. It ships last. See ADR 0011.
_Avoid_: root repository, parent repository.

**Home setup**: making a project's home repository: the flow daemon makes the folder a repository, clones or makes the repositories in it, writes and commits its files, and can make it a private GitHub repository. Its **standing** is how far it is, as the daemon sends it. See ADR 0022.
_Avoid_: bootstrap, init, scaffold.

**Flow daemon**: `gerdr --flow`, one per user: the one writer of features' `feature.json` and of projects' files (ADR 0024). A gerdr loads features from it, changes them only by commands, and hears every change. It also runs the flow: its engine watches the stage agents and starts them, on a gerdr's commands and on its own. It links to other machines' flow daemons, and ends after 10 minutes with nothing to do. See ADRs 0013, 0014, 0015 and 0016.

**Turn**: one way into the flow daemon (a client's command, a lease, a line typed, the results of work), done in one order: the records made the engine's, the work, what the flow said saved and sent where the work says, then the mirror (`Daemon::turn`). The tick ends as a turn does.

**Flow view**: what a client holds of the flow: the records, the mirror and the flow settings, as the flow daemon sends them (`flow::View`). A client reads it and changes it only by commands; the daemon's engine holds one too and keeps it current. The view takes what the daemon sends itself (`View::take_record`, `take_gone`, `take_mirror`): one version rule for every client. See ADR 0016.
_Avoid_: cache, snapshot, client engine.

**Web view**: `gerdr --web` (`--phone` the same), the page a phone or a browser reaches over the tailnet. A flow view client of kind web: it says so in its hello, forwards only `Load`, `Subscribe`, `Command`, `DiffOf` and `Chat`, and is never asked to do what the flow says; what its commands ask of herdr or a desktop is done by the desktop running the project's flow or the daemon. Nothing of it reaches a desktop but through the daemon. Linked to the daemon only while a page asks. See ADR 0018.
_Avoid_: phone server.

**Flow button**: what a button the flow puts on a toast or an ask does, in words every client reads (`flow::button::Button`): a command, a target to open, or pausing the agents. A desktop does it through its own menu action or confirm; a browser sends the command or opens its page. See ADR 0018.

**Mirror**: what the flow daemon tells its clients of what runs: the jobs under way, the stage agents' standing, the retros, the checks, the features being started, other machines' views and load (`flow::engine::Mirror`). Part of the flow view: the daemon keeps it current where the run changes and sends it when it differs.

**Command** (flow): what a gerdr asks the flow daemon's engine to do to a feature (`flow::Act`: start, resume, stop, tell, nudge, ready, approve, send back). Answered `Done`, with what the act answers and the records it changed, or `Refused` with why. Every client reads the reply the same way (`flow::outcome`); an answer that isn't of the type its reader expects is not done, never a default. An Act whose answer is read declares its type in `flow::acted` (ADR 0039).
_Avoid_: flow server, state server.

**Workspace record**: what a project remembers of a workspace: its kind, folder, herdr id, tabs and the commands its panes ran, to bring it back. One is `unopened` until a window first shows its project: added from a browser, or a new project's home. `projects::records` decides when each is forgotten.

**Shared project file**: `.gerdr/project.toml` in a project's home folder, in git: its name, workspaces and tabs, start and stop commands, tickets, repositories (`[[repo]]`) and portable workflow keys. A base, not the project: a teammate's project starts from it, what the team changes in it later is taken where the user didn't change it too, and what the user changes stays in their own project file until Port to shared. See ADR 0008.
_Avoid_: team project, project config.

**Project settings**: a project's `workflow`, start and stop commands and ticket repositories, in `projects/<id>.settings.json`. Only the flow daemon writes them; clients change them by asking it. Its keeper (`projects::settings::Held`) changes them only on the stamp the asker last had, takes the file edited by hand, and says once when it is broken and again once it is mended. See ADR 0021.
_Avoid_: project config, workflow settings.

**Shared sync**: setting the shown project against its shared project file: taking what only the team changed, marking what the user changed (Port to shared) or both did (Take shared). Its items are the workspaces in the home folder but for sides, features' and the Cursor app, plus the commands, tickets and portable workflow keys. One module, `projects::shared_sync::SharedSync`; the shell runs the effects it returns.

**Side**: a workspace a user opens beside a project that isn't the project's: gerdr's own repository, `~`, the Cursor app, anything else of the user's. Shown under the sidebar's Sides heading: one the user moved there (Move to sides), else, when the home holds a shared file, the Cursor app or one whose folder is outside the home; Move to project keeps one out. Never in the shared project file.
_Avoid_: extra workspace, scratch workspace.

**Checks group**: the sidebar row holding a workspace's Verify check cards, folded by default: "Checks", then how many there are, how many ran (green) and failed (red), with a spinner while any runs or waits. Its chevron folds it (kept in the workspace's record); a click, or Prefix then Alt+Shift+V, opens its menu: each check to show or dismiss, and Dismiss all. Its "×" on hover dismisses them all in one click; so does "Dismiss N checks" in the menu of its feature's workspace row or feature row. Cards of test commands the user ran stay loose. `chrome::sidebar::ChecksSummary` counts it.
_Avoid_: check run list, test group, verify group.

**Clone missing repos**: cloning the shared project file's `[[repo]]` entries not yet under the home, each in a terminal of a Clone tab, then running the project's `workflow.setup` commands for that folder; once all are done, the workspaces in the cloned folders open. Offered by Share and by the warning naming a workspace whose folder is missing, and for a project cloned from its home's url; it always asks first, listing each repo's url and setup commands, and asks again if they changed before the yes.
_Avoid_: fetch repos, checkout.

**Port to shared**: writing one of the user's own changes (a workspace, a workflow key, the start or stop commands, the ticket repositories) into the shared project file, for the user to commit. It shows the lines it changes first, and changes only that item, the file's comments kept. Offered for an item marked Changed (the user changed it since last taking or porting it, the team didn't) or Only yours (never in the file).
_Avoid_: push, sync.

**Take shared**: replacing the user's own value of an item with the shared project file's, where both changed (marked Shared changed). Where only the team changed it, gerdr takes it unasked, but for a workspace the team dropped (marked Shared changed; Take shared closes it). Not for the setup, cleanup and sandbox preparation commands, the checks and their time limit: features read those from the file in their own folder (ADR 0030), so there is nothing to take.
_Avoid_: pull, reset.

**Retro**: an optional look back at a shipped feature. Its own agent reads what gerdr kept of the feature and writes proposals shaped as a brief (`retro.md`). Approved, the retro becomes a new feature that starts at Plan. See ADR 0001.
_Avoid_: retrospective stage, post-mortem.

**Context**: how many tokens an agent's last turn sent its model, against the model's window ("context 84k / 1M"). Kept on each stage run and fix round, so it shows how full the agent ended.
_Avoid_: context window (that is only the model's limit), context repo (a repository a feature reads but doesn't change).

**Milestone tokens**: how much a Build agent's context grew while it built one milestone, read when its tick was first seen. A fresh agent's first milestone counts its whole context.
_Avoid_: cost, usage (those are the billed totals in the stats panel).

**ACP host**: gerdr itself, run by an ACP agent's command name (`cursor-acp`) in a herdr pane. It drives the agent's ACP server, writes the chat's log and tells gerdr and herdr what happens. See ADR 0002.
_Avoid_: ACP client (gerdr's chat isn't one), bridge.

**Grok**: the agent CLI (`grok`) Cursor's update switched `cursor-agent` to: Cursor's agent underneath, signed in to Cursor, its chats in `~/.grok/agent-host/sessions/<id>/session.sqlite`. An agent of its own in gerdr (`AgentKind::Grok`), beside Cursor; while `cursor-agent` leads into `~/.grok`, Cursor counts as not installed.
_Avoid_: Grok CLI as a name for xAI's own CLI, Cursor (for a chat Grok ran).

**Shared command**: a command leaf of a workspace's tabs in the shared project file, linked to its pane by `PaneRecord::shared`. After a reboot a workspace in the file starts only these, typing the file's line in the workspace's folder. A pane with no leaf there is an **extra pane**: it keeps its layout and last command, but nothing starts in it. See ADR 0028.

**Last command**: the last command a terminal pane ran (`PaneRecord::last`), kept after it ends and after a gerdr restart until the pane closes. The pane's Restart button reruns it. Agents and full-screen programs (editors, pagers) don't count. See ADR 0028.

**Run command**: a command of a project's settings (`workflow.run`), by repository. A sandbox runs them from a feature's worktrees; the flow daemon runs them from the main worktrees, each in its pane, asked by a window or a browser. See ADR 0025 and ADR 0029.

**Its pane** (of a run command): the pane of the project's own workspaces a run command runs in and sticks to: where it ran last, else its shared leaf's pane, else a new tab of its own in its repository's workspace. It goes with the pane when the user moves it. See ADR 0029.
_Avoid_: console, Run workspace (before ADR 0029 the commands ran in a workspace "Run"), project run (an agent's work for a team).

**Project run**: an agent's work for a team's project, of no one feature: the retro across features (the team's feature records since the last one) or the architecture review (the whole codebase, every so many days, nudging only its owner). It writes proposals; approved, they become issues on the team's tracker, or features, one per proposal.
_Avoid_: team retro, scheduled run (nothing starts on its own).

**Umbrella issue**: the issue a project run files last, labelled `gerdr-retro` or `gerdr-architecture`, assigned to whoever ran it, listing what it read and the issues it filed. The newest one says when the next run of its kind starts from or falls due.
_Avoid_: tracking issue, epic.

**Git runner**: the one module that runs gerdr's git commands (`git::runner`: `read`, `run`, `run_bytes`). It never prompts, kills a command that runs past its time limit, takes the repository's turn for a write, and says in one line why a command failed. See ADR 0003.
_Avoid_: git helper, git wrapper.

**Agent driver**: the one module that acts on an agent's pane (`chat::drive`): types a line, switches its mode, picks its model or effort, compacts it, opens its own menu and answers what it waits on. One guard runs before every action: the agent in front, not its shell; not paused (when the caller knows); not waiting on an answer, but for an action that answers it. The desktop chat and the flow daemon act through it, each with its own pane I/O; a web client's chat acts through one of them (Chat act). See ADR 0010.

**Held reply**: a reply waiting for its agent's compact ("Compact and send"): gerdr holds it, one per pane, and sends it once the agent worked through the compact and is idle again, or gives it back to the side that wrote it. Owned by `chat::compact_send`.
_Avoid_: agent client, agent controller.

**Screen**: one read of an agent pane's screen (`chat::screen::Screen`): its last 60 rows with their colours, in screen order, the empty ones at the bottom left out. It also gives the plain view the readers under the reply box take: its last rows that aren't empty, trimmed, last first.
_Avoid_: rows (for a Screen), screen state.

**Screen facts**: what an agent's integration reads off a Screen (`chat::screen::facts`): the menu it waits on, its own model or effort menu, and the model, effort, mode and suggestion it shows. The desktop chat, the agent driver and the phone all read them there; `screen::apply` takes them into a pane's chat and returns the effects the shell runs.
_Avoid_: screen state, screen info.

**Chat offers**: what one agent pane's chat offers right now: its modes, models and effort levels with the one it is on, whether it can compact, its Auto-approve, and its context. Worked out once from its Screen facts and what its transcript says; the desktop chat and the phone show it, and the agent driver acts only on what it offers.
_Avoid_: caps (that is what an agent kind can switch, not one pane now), capabilities.

**Steps line**: the tool steps and thinking between two things said, folded under one counted line, such as "Ran 2 commands, read 1 file", with how long they took, how many failed and the tool still running. `chat::rows` builds it; the desktop chat and the phone both draw it, and it opens to show its steps.

**Reach**: what a git command does, as its caller names it to the git runner: a read (asks only, takes no lock), local (writes here) or network (talks to a remote). It sets the time limit and whether the command takes the repository's turn.
_Avoid_: kind, mode.

**Diff kind**: what a diff shows: a worktree's changes, a commit, a stage's file under review, or a feature's code review (`git::worktrees::diff::Kind`). Each kind says once what the diff permits: edits, restores, comments and opening in Zed, each allowed or refused with the words why (`git::diff_view::Permits`). Its keys, clicks, footer and F1 all read that answer.
_Avoid_: diff mode (Preview, Review and Split are a file's modes), read-only diff.

**File's page**: a stage's file drawn as a page in its file's tab, beside or instead of its review, in Preview and Split. What it shows of the review in each mode (its page cards, its dots, the caret's block and chips, what Up and Down go between) is worked out in one place, `features::file_page`; the chrome paints it, and presses on it answer from it as it was drawn.
_Avoid_: doc page, doc mode (the code says "file's tab").

**File's owner**: the feature, agent chat's plan card or project run a file's tab belongs to (`DocOf::owner`), and where a shown file's tab gives way to as it closes or is done with: the feature's tab, the agent's pane, or the tab the user came from (`FileOwner::gives_way`). A shipped feature's retro is the feature's.
_Avoid_: doc owner.

**Line comment**: a comment on lines of a feature's file under review (the brief, a plan, the fix plan), made in its review tab or in the web view, sent with Send back and deleted once the file is approved or sent back. Kept in the feature's folder (`<stage>-comments.json`) and written only by the flow daemon (`Act::DocComment`). See ADR 0019.
**Code review comment**: a comment of the user's on the code in Code review: on lines of the diff, on a file, or on the change as a whole (a general comment). Kept in the feature's folder (`code-review-comments.json`), written only by the flow daemon (`Act::CodeComment`), and sent to fix with Plan fixes or Make fixes (`Act::CodeReviewFixes`). See ADR 0020.
_Avoid_: draft (it is no draft once written).

**DiffOf**: what the flow daemon answers of a feature's diff for a browser (`Request::DiffOf`): its files with their viewed ticks and the gate Approve asks, and one file's hunks. See ADR 0020.

**Page card**: a review comment drawn under its block on a file's page, with the review's own rows and buttons. In Preview every comment gets one; in Split only those written on the page do, and the review's own show as dots.
_Avoid_: comment bubble, inline comment.

**Finding**: what AI review flags on a line of the feature's diff, with a severity, a fix and where it stands (undecided, to fix, dismissed, sent, fixed). The diff shows it as a comment with a `review::Flag` (`ItemOf::Finding`), decided with `f` and Del.
_Avoid_: issue, problem, review comment (that is the user's).

**Page search**: find in the page of a stage on the feature tab (`/`, Ctrl+F or the bar's search button): it tints every place the page's text says what is typed and hides nothing, and Enter or `n` go from one to the next, opening the folded card it is in. A file's page on its tab searches the same way. What it finds are *matches*, never findings. Owned by `features::page_search`.
_Avoid_: filter (it hides nothing), finding (that is AI review's).

**Suggestion**: what Plan review flags on a line of the plan: a change to make or a question to answer. The plan's page shows it as a comment with a `review::Flag` (`ItemOf::Suggestion`), decided with the same keys as a finding.
_Avoid_: finding (that is AI review's), proposal (that is a retro's).

**Review comment**: what the user writes on a line or a file of a diff, or on the change as a whole (`review::Comment` with no flag). It is saved, copied for an agent and sent to Build; findings and suggestions are not.
_Avoid_: note (a note is the user's comment on a finding, kept in its card), annotation.

**Diff read**: one read of a checkout's diff, off the event loop, which `Reads` starts, skips when unchanged, or reads again (`git::diff_read`). One runs at a time per checkout (the repos panel's), worktree or commit (the worktree diff's) or feature (its code review's); one wanted meanwhile runs once it is in, and the one in still shows, unless a file was edited from the diff meanwhile (`Reads::edited`). A read whose files, commit and base stand as the diff shown had them (`Seen`) reads no diff.

**Diff on show**: the one diff that input goes to when several are open: the worktree diff, then the repositories panel, then a feature's code review tab, then the inline review (`Shown::of`). See ADR 0009.

**Drawn**: what the last frame laid out where, per surface (`chrome::Drawn`). Input answers hits, hover, controls and fields from it, never from a layout of its own. See ADR 0007.

**Popup**: anything gerdr stacks over the apps or in a tab, in `Overlay::ORDER`: the dialogs, the panels, the menu, the toasts, the help, the welcome screen, the feature panel and a file's tab, the criteria strip, a name being typed, a chat's reply box. Each is one module: its `Facts` and its glue to the router (`overlay::Popup`). See ADR 0005.
_Avoid_: overlay for the idea (`Overlay` is only the enum), modal (a dialog is one class of popup).

**UI model**: what gerdr shows and how it takes input, apart from the shell (`ui::Ui`). It reads plain facts the shell gathers and answers with effects; tests drive it with no compositor. So far key routing (`ui::keys`), pointer routing (`ui::pointer`), and the state of the popups without a sender, the chrome's hover and the toasts. See ADR 0009.

**Panel jobs**: what a panel has under way off the event loop and the sender that hands it back (`WorktreeJobs`, `RepoJobs`, `InboxJobs`, `MachineJobs`, `ChatJobs`, `FeatureJobs`), kept on `Gerdr` apart from the panel's data in the UI model. See ADR 0009.

**Grab**: what the left button holds and drags from its press to its release (`ui::pointer::Grab`): a divider, a workspace row, tab or pane moved, a scrollbar's thumb or a chat's scrollbar, a selection in a text field, on the diff on show, in the scrollback viewer, on the feature page or in a chat, a Reload held. The pointer holds at most one: a new press replaces it, and the release ends it (`Effect::End`). Motion, the release and the cursor read it, and only its edge scrolls past what it selects. See ADR 0009.
_Avoid_: drag (a `Drag` is a divider), hold; not a client's grab of the pointer (smithay's `is_grabbed`).

**Shell**: the compositor side of gerdr: smithay, the windows, the backend, the seat. It feeds the UI model and runs its effects.

**Effect**: what the UI model asks the shell to do, as data (`ui::keys::Effect`, `ui::pointer::Effect`): give a popup the key, paste, run an action, open a menu, drop what was dragged. Run in order: a key's once the keyboard's filter is done. The feature glue's decisions on `Features` and `Feature` return effects the same way (`ProbeEffect`, `KeyEffect`, `TabEffect`), and so do the repositories panel's steps (`RepoEffect`: read diffs or a log, save, replay held keys, run the panel's outcome), though they are not part of the UI model.

**Ask queue**: the asks waiting on a pane's agent (hook asks held on their connections) and which one its card shows: the oldest, on the desktop and the phone alike. Settled by live events, passed back on timeout, or once the pane's screen shows unless the agent's TUI asks beside the wait (`tui_prompts`). Owned by `chat::live::Asks`; the shell writes the answers it hands back. A desktop holds the queue of the herdr session it follows; the flow daemon holds that of each session no desktop listens for (`flow::live`), for the web view.

**Chat act**: what a client's chat does to an agent pane, sent as a command with no slug (`Act::Chat`): a driver action (a line, a mode, model or effort, a compact, a menu answer), an ask answered, a compact and send, or the held reply taken back. The desktop running the project's flow does it with its own chat; with none, the flow daemon does. What a web client shows of the pane's chat beside its screen comes the same way (`Request::Chat`). See ADR 0018.

**Choice** (of an ask): one of the answers an ACP agent names for its permission ask, in its own words, with its kind (`allow_once`, `allow_always`, `reject_once`, `reject_always`). The card offers each; the answer goes back as its place among them (`AskReply::Choice`). Owned by `chat::live::Choice`.

**Auto-approve**: an agent's own setting that runs every tool without asking (Grok's `/always-approve`). gerdr only types the command and shows what the agent says; it never stores it.

**Golden case**: one picture of a chrome surface that the tests paint, by name, at each theme and scale. Its hash is recorded in `src/chrome/golden/hashes.txt`, and with `GERDR_DUMP_DIR` it is written out as an image.

**Bless**: running the golden tests with `GERDR_BLESS=1` to record the hashes the cases paint now, for a change made on purpose.

**OS seam**: a module of `src/sys` that does one kind of OS work for the rest of gerdr, named by what it does (`process`, `lock`, `isolate`, `watch`), never by the Linux tool behind it. Its `mod.rs` is what it offers, with no OS type in it; `unix.rs` and `linux.rs` do it on Linux today, and another system gets files of its own. Code outside `src/sys` makes no OS call (`sys::guard`). See ADR 0017.
_Avoid_: platform layer, OS abstraction, wrapper.
