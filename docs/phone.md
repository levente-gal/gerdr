# Web view

A web page of your features, for a phone or a browser on another computer. Its home (`/`) is a simple list: your projects, the open features (those waiting for you first) and the agents. A project opens at `/p/<project>` with the desktop's layout: its workspaces down the left, each with its agents, branches, worktrees and CI, and the open workspace's tabs (Run, which can't be closed, then a tab for each console, agent or feature you open, and Git, Settings and New feature). On a screen 640 px wide or less it moves to `/m/<project>`: the workspaces fill the screen, and a workspace shows its tabs as a row across the top, with a lighter Git tab. The server draws every page (ADR 0027). Its colours and sizes are gerdr's own theme, light or dark as the browser prefers.

It shows:

- your projects, the one last used first, with their folder, whether they run, and how many features are open. Tap one for its page: its features, repositories and settings
- every open feature, those waiting for you first, as its sidebar card shows it: stage dots, the stage's line, and a coloured edge for working, waiting or failed
- each feature's rail as its feature tab draws it (each stage's mark, short line and agent, and the line back to Build), and, from another stage's page, what it waits for: a tap goes to that stage
- the page of the stage it is at, as the desktop's stage page says it in words: its agent, the stage's file to read (the brief, the plan, the final plan), Build's progress (tap it for the milestones, ticked as they are made), fix rounds (folded: tap one for what it fixes; rounds before the latest fold under Earlier fix rounds), Verify's checks, AI review's findings, the Ship check. Tap a stage on the rail for its page. Latest files lists a stage's files: the fix plan and Verify's evidence unfold in place, the fix plan open while it waits to be made; the others (decisions, research, the build log) open on their own page
- its history, folded: the last event shows, tap for the latest 50
- the agents of workspaces that aren't a feature's, under Agents in <project> below the features, one group per workspace: workspaces with an agent waiting for you first, and in each, those waiting for you, then those done, then those working. Each row shows the agent's title under its name, as its sidebar card does
- each agent's state (working, waiting for you in amber, done in green when it finished and you haven't looked, idle) and its page, read again every 2 s. The page shows the agent's chat, read from its transcript, as gerdr's chat view draws it. Your words, its replies and its plans show in full; each step (thinking, a tool, an edit, a subagent) folds to one line. Show screen in the page's ⋯ menu shows the last lines of its pane instead, and Show chat goes back; the choice holds for every agent. An agent whose transcript gerdr can't find shows its screen
- on the screen, scrolled to the top, more is read (1000 lines, then all it keeps, without colours). Claude Code on the alternate screen keeps nothing above its screen: scrolled to the top, its chat's transcript shows, who said what, above its screen
- while an agent works, a row under its output and the page's head say so, with how long its turn has run. Scrolled up, the last of your words above the view stays at the page's top, three lines at most; a tap goes to it

What runs blinks: a working agent's dot, and the stage dot or rail node at work. It stays still when the phone asks for reduced motion.

It reads the feature files on disk and asks herdr. The cards, the rail and the stage pages come from the running gerdr; without one, a stage's page shows its file alone.

## What it can do

From a new feature to Ship, every step can be done on the phone, Code review, Manual test and the sandbox included. What opens a window or a terminal (the sandbox's app windows, its shell and terminals, a file in Zed) is desk work: the page says so where it offers them.

- **Projects.** Add a project, under the projects, makes a project of a folder on gerdr's machine: pick it from the folders listed, or type it. A folder with a team's shared file starts as the file says; its features read their setup, cleanup and sandbox preparation commands and their checks from the file in their own folder. Clone a repository, on the same page, clones an address (or GitHub's `owner/repo`) into the folder shown and adds it; git can't ask for a login there, so a repository that needs one is cloned once from a terminal first. A team project whose shared file lists repositories not in its folder yet shows them, with the setup commands each runs: Clone and set up… names them all and asks before anything runs; if they change before the yes, it asks again. Each one's log shows on the project's page as it goes, and a failure stays there until Dismiss. Stop… ends them, after asking; a script still running after 30 minutes is stopped. A repository cloned already stays. New project with a home repository, under the projects, makes a project with its home repository (the repositories it holds, its shared file and an AGENTS.md): give it a name, a folder (or the one proposed) and its repositories, a line each, to clone or to make new. The flow daemon looks first; you then change the shared file and AGENTS.md, tick what else in the folder is committed, give the commit's author and choose a private GitHub repository for the home. Nothing is written before Start. Its steps show as they are done. A step that fails says why, and Go on tries it again; when gerdr couldn't make the GitHub repository, paste the address of one you made. Once done, it offers the ignored files your other checkouts have (an `.env`, say) to copy into the fresh clones, and Open the project shows the project. Not on the web: an agent drafting the home's files, and a GitHub repository for each new repository. A project's ⋯ menu has Rename… and Forget…. Forget asks first, naming unfinished features, and never removes your files; a project that still runs, or is open in a gerdr window, can't be forgotten. A gerdr window shows these changes at once, and opens an added folder when it first shows the project.
- **Run a project.** A project's page lists its run commands (those its sandboxes run, under Sandbox in its settings). Start runs the project's start commands, then each run command in its repository's main worktree; one written with a `#` only when started on its own page. The first Start or Restart lists every command it would run (start, run and stop) and asks whether you trust them; it asks again once they change, after a pull, say, and Stop project… lists them too while they aren't trusted. What runs is what the question showed: a command edited after it isn't run, and a settings file that doesn't read runs nothing until it is fixed, though Stop running and Stop project… still stop what runs. Tap a command for its console: its last 1000 lines, read again every 2 s, with Start, or Stop and Restart. Nothing can be typed there. A command that ends on its own keeps its console, says its exit code and sends one notification; nothing starts again by itself. Stop running presses Ctrl+C in each, and leaves agents alone. Stop project… asks first, naming the agents it stops, then runs the stop commands; a project open in a gerdr window is stopped there. A window shows the consoles as a workspace called Run.
- **Repositories.** A project's page lists its repositories, each with its main worktree's branch, what there is to push and pull, and its changed files. Tap one for its page: Pull (fast-forward only), Push… (asks first, never forced), New branch… (made from where it is, and switched to), and its branches, each with Switch. A switch is refused with the reason: changes that differ on that branch, a merge or rebase stopped half-way, or the branch checked out in another worktree. Its changed files open to a read-only diff; commit, stash and discard stay in a gerdr window. After a switch or pull while its run commands run, the page offers to restart them. The web server runs these git commands itself, as a window's repositories panel does.
- **New feature.** The list's New feature button asks for the project, a title, the repositories it changes (for a project of several), the agent Discover runs on and, if you like, what it is for. Under Starts from, each repository's base can be picked from its branches; under Also changes, repositories of other projects join it, as the desktop dialog links them. gerdr makes the feature as its New feature dialog does and starts Discover. Discover's agent starts from what you wrote, else from its own question. The feature's page opens at once on its start's steps (Stop, then Retry and Discard once a step failed), and becomes its page once it runs.
- **From an issue.** Start from an issue… lists the open issues assigned to you that the project's inbox reads (GitHub, its ticket boards, Linear, its team's ready ones). Pick one: gerdr reads it and takes it, titles the feature after it, and Discover's agent starts from its text, as a start from the desktop's inbox does, with no dialog to fill in.
- **Project settings.** Project settings, under the features and in a feature's ⋯ menu, has the desktop panel's pages: Features, Repositories with a page for each repository, Sandbox and Project, down the left on a wide screen and across the top on a phone. Each setting has the desktop's control: a box opening what it can be, the one in use ticked, choices side by side, or a field in a sheet over the page; a list has Add at its title and a `⋯` on each line. A change saves at once and its message has Undo. Take and Port are there for what differs from the shared file; Port shows what changes in the file first. Each row says the shared file's value where it differs, and "Compare with the shared file", under the pages, shows the whole file against what porting all that differs makes of it. The Shared file page lists what differs as the desktop's does; with no file, its Share writes one. If the settings changed since the page showed them, the change is refused and the page reads them again. Run now is the desktop's, as it opens a terminal, and so is suggesting a command seen running in one.
- **Pull request review.** Review pull requests… lists the open pull requests of the project's repositories (one per repository; one whose required checks failed can't be picked), the agent AI review runs on, and a title. Start review makes it as the desktop's review dialog does; it shows in the list once its worktrees are made.
- **Stage page buttons.** A feature's page has the same buttons as the desktop stage page, each on the card that holds it: Continue, Plan fixes, Run checks, Run again on one check, Restart, Skip review, Reopen and the rest. Buttons that only show or open something on the desktop are left out. A brief or plan waiting for review also gets Approve. The rare ones, Start over… and Set up again, are in the ⋯ menu at the page's top right.
- **Manual test.** Each criterion opens to its steps in full, with Pass and Fail… (which asks what went wrong), and the screenshots of its failure. Passed criteria and done issues fold under Passed or done, so the open ones show. Add issue… sits under the criteria; an issue of one line shows all of it as its title, and has Edit… and Delete. Mark passed stays greyed until every criterion passes, as on the desktop; tapped all the same, it says which are left. AI review's decided findings fold the same way.
- **Sandbox.** Manual test's page says how the sandbox stands, as the desktop's does, with Start sandbox… (it lists what it runs; what runs is picked on the desktop), Stop…, Restart, Reset data…, and Fix with agent once a Prepare step failed. Show log shows that step's output. While it runs, its app's pages are links (Open app, then each page by name). They are this machine's addresses (`http://localhost:3000`): from another device, put the port on the tailnet too (`tailscale serve --bg --https=3000 3000`, say), and open it at the tailnet's address. The web view opens no port itself. Its terminals, its shell and Open to network are the desktop's.
- **Ship.** Ship's page has each repository's way (Pull request, Merge only, Nothing) and its tick boxes, as the desktop's: a tap ticks one. Ship asks with the desktop's Ship sheet: the steps it takes, then, when it squashes, the commit message to edit (the feature's title and summary to start with); Ship sends it. With nothing ticked, Finish… asks as the desktop does; held up only by a base to pull, it offers to pull it first. Push base ticks the push and asks the same way. The page shows the steps as they run, and what came of them. Write summary (or Write again), Pull, Fix CI, Run again, Reopen and an agent for a conflict or a problem are there too. A pull request's review posts (Comment…, Approve…, Request changes…), pushes and finishes as on the desktop, asked with the same words. Reopening one reads its checks first, as the desktop does.
- **Agents and models.** An agent card that hasn't run, or the Build card saying where the next fixes go, has the agents to pick for the next start, its model and its effort (type the name or level; empty is the agent's own default). Build's card picks one agent for all milestones or a fresh one each, and for fixes, the same agent or a fresh one.
- **Text the desktop asks in a field.** A button whose desktop opens a field asks on the phone first, in a sheet over the page (Enter breaks the line, its button sends; Cancel keeps what you wrote for the next time that button asks): Dismiss… and Reject… ask why, Comment and Answer ask for the text, as does Accept on a question not yet answered. Add comment… or Add suggestion… asks what should change.
- **Findings and suggestions.** The findings card counts what is left to decide by severity, as the desktop's pills do; its bar shows what was taken in green and what was dismissed in grey. Each card has the desktop's stripe for what it was decided to be, and says the review round that raised it last. A finding names its file and line; tap it for the full path. A suggestion shows the plan line it quotes and its evidence, each quote as code of its file from its line, coloured as the desktop colours code. A card still to decide shows open, a decided one folded; one you fold or open stays so in this browser. AI review's findings and Plan review's suggestions are decided on their cards: Fix or Accept, Dismiss… or Reject…, Reopen, a comment, deleting your own.
- **Research.** Discover's page has a card per question: what it asks and why, and how it stands. An answered one opens its answer. A stopped one has Run again. One at work has Stop, which asks first: its agent's tab closes, and the question shows as stopped.
- **Docs.** A file shows as GitHub shows markdown: tables, task lists, code coloured as the desktop colours it, in gerdr's theme. Its images show when they are files in the feature's folder; others show none. Raw HTML in it shows nothing.
- **Line comments.** A brief, plan or fix plan waiting for review takes line comments where it shows, as its review tab does on the desktop: tap a block of it (a paragraph, a list item, a table, a line of code), or select text across blocks and tap, and write the comment. Each shows under the line it ends on (in a list, under that item), with Edit comment… and Delete. The flow daemon keeps them, so the desktop's review tab shows the same ones, and those written there show here.
- **A file waiting for review.** Opened on its own page, it has its review tab's buttons on top: Approve, Send back… (asks what should change), Comment on file… (a comment on the file as a whole) and Clear review… (asks first). Approve asks first while comments would go unsent, as the desktop does.
- **Code review.** Code review's page has Review code, which opens the feature's diff as the flow daemon reads it: its files, each with its viewed checkbox ("3 of 7 files viewed"), changed since viewed or not committed said beside it. Tap a file to unfold its diff: old and new line numbers, the code coloured as the desktop colours it, long runs of unchanged lines folded (tap to unfold). A binary file is listed but not shown, as is a file of more than 3000 lines. Tap a line, or select across lines and tap, to comment on them; Comment on file… comments on the file, Add comment… on the change as a whole. Comments and AI review's findings show under their lines, with Edit comment… and Delete for yours; general comments, and your own findings on no file, on top under General comments; findings on no line of the diff under Findings not on a line of the diff, each with its file and line. On top: Approve (greyed with why while files aren't viewed, comments wait or findings hold it up, as on the desktop: the same gate), Plan fixes and Make fixes (your comments go to the Build agent), Same agent or Fresh agent for the fixes, and Clear review… (asks first). The flow daemon keeps the comments and ticks, so the desktop's review shows the same.
- **Send back.** A brief, plan or fix plan waiting for review can go back to its agent with your comment. Its line comments go with it, and are listed above the box. Approve asks first while some would go unsent.
- **Agents.** An agent's page has a reply box (Enter breaks the line, Send sends it), an attach button, keys for its menus (Esc, 1, 2, 3, ↑, ↓ and Enter: in Screen view, under Keys) and Close tab in its ⋯ menu, which closes its tab as on the desktop: a research agent that stopped without an answer holds up Approve until then. A workspace's agent has no Close: close it on the desktop. Scrolled up from the end of its page, a ↓ button above the reply box goes back to it. A reply that starts with `/` lists the agent's commands above the box, as the desktop chat does; a tap fills one in. Over the empty box, Claude Code's suggestion of what to say next shows; a tap fills it in. Under the box, the agent's modes (Build and Plan, Claude Code's Auto, Manual, Edits and Plan, …) show with the one it is in lit; a tap switches it there, as the desktop chat does, and says why when it can't.
- **Model, effort and context.** Beside the modes, a button names the agent's model, and one its effort, where it has one. Each opens a list over the reply box. For Claude Code's and Cursor's models and every agent's effort it is gerdr's own list, with a search; a pick types the agent's `/model` or `/effort`, or gerdr picks the level in the agent's own effort menu. Codex's, OpenCode's, pi's and Antigravity CLI's models show their own menu, read off their screen: tap a row, type in its search. The row also says how full the agent's context is ("context 84k / 1M"). Compact has the agent compact it, but not while it works.
- **Files.** The attach button adds files to the reply, as does a picture pasted in the box. Each shows as a chip over the box; a tap takes it off. A photo goes as a JPEG of at most 2048 px, and a file may take 20 MB. Each is saved in `~/.local/share/gerdr/chat-files/`, and its path goes after your words, for the agent to read.
- **Asks.** An agent that asks gerdr first, through its hooks, asks on the phone too, on a card over the reply box. A tool's ask shows what it would run, with Allow and Deny. A plan to approve shows whole. Questions come one at a time, with their options, an Other box, and Answer in terminal, which hands them back to the agent's own menu. With gerdr open on the desktop, its chat holds the asks and the page answers them there; with none, the flow daemon hears the agents' hooks and holds them for the page (an ask waits 10 minutes, then goes back to the agent's own menu). Agents ask only once gerdr's hooks are in their files. A gerdr window adds them itself; with none, the projects page asks once, naming the files, and the flow daemon adds them. Undo stays there: it puts back what each file held, unless you changed the file since, and then gerdr adds no hooks, in a window either. No adds none and asks no more.
- **Side questions.** A reply that starts with `/btw` is a side question: gerdr follows its answer (the desktop, else the flow daemon), which shows on a card over the reply box. Earlier ones fold under it. Hide puts the card away on this phone until a new one comes. The ⋯ menu lists this run's side questions by what they ask; a tap shows one again.

Every text box grows with what is written in it, up to five rows. Past that it scrolls, and a shade along its top or bottom edge shows there is more that way.

A button asks first only what the desktop asks for it, from the same press plan: when something is lost or can't be undone (an agent at work stopped, comments left unsent, a merge aborted), in a sheet whose button says what it does, red when it loses something. Everything else goes at once, picks and marks included, and a decision says what it did with Undo while it can be undone. Close asks too. A feature another machine writes shows no buttons: act there. gerdr does the press as the desktop's click would and its messages show on the phone. If gerdr asks for a confirmation, the phone asks you instead.

Presses go to the flow daemon (see How it is reached), and so does what is typed to an agent: the gerdr on the desktop running the project types it, as its chat would, else the daemon does. What went wrong typing shows on the page's next read.

## Notifications

The phone can get a notification when, while you're away from the desk:

- an agent needs you, or finishes;
- a brief, plan, final plan or fix plan is ready for review;
- a feature needs you otherwise: Build stops or is blocked, a round's fixes stop, Plan review or AI review has its results;
- a pull request's checks finish.

Tap one to open its feature or agent; a CI one opens the pull request. Turn them on at the bottom of the feature list, with Turn on; Send a test checks they arrive. Each phone turns them on for itself. On an iPhone, open gerdr from the home screen first: Safari gives a page notifications only there (iOS 16.4 or later).

Away means no key or pointer on the desktop for 2 minutes, as niri (or another host with ext-idle-notify) tells gerdr; a host that can't tell counts input to gerdr only. While you're away, an agent on screen counts as unseen, so the desktop notifies of it too. Something that happens after your last key or pointer, before the 2 minutes are up, reaches the phone once they are. An agent that still needs you is reminded of on the phone at most every 15 minutes.

Each notification is pushed once. With gerdr open on the desktop, the desktop pushes it, as it knows whether you're away. With none open, the flow daemon pushes it, whether the web view runs or not. The web view itself never pushes a feature's notification.

gerdr sends the notifications itself, through `curl` to the push service of the phone's browser (Apple's, Google's or Mozilla's). Each is encrypted for that phone; the push service sees only where it goes. It keeps a note for up to 4 hours while the phone is off. A phone's address and gerdr's key are in `~/.local/share/gerdr/phone/`. A notification that couldn't go shows on the "!" badge.

## Keys

The wide page takes the desktop's prefix (Ctrl+B, or the config file's `[keys] prefix`), then the desktop's key for the action, as the config file sets it. That works in fields too; a small note says the prefix is waiting, and `Esc` cancels it. What the web runs:

- `N` / `P`: the next / previous tab; `1`…`9`: that tab (Run is the first)
- `Shift+X`: close the tab (Run stays open)
- `Down` / `Up`: the next / previous workspace
- `Left` / `Right`: back / forward
- `G`: the Git tab; `.`: Settings; `Alt+N`: New feature
- `Shift+F`: the sidebar's Features list
- `?`: the keys, as a sheet

The sidebar's links take the browser's own `Tab` and `Enter`. Git, Settings and New feature say their keys in their tooltips. The phone's shell (`/m`) has no keys.

The Git tab takes the desktop git panel's keys while it is open, except the chords the browser keeps for itself (Ctrl+W, Ctrl+T, Ctrl+N, Ctrl+Tab, Ctrl+PgUp/PgDn). Ctrl+N's new branch is also Ctrl+S, typing its name, then Ctrl+Enter. Elsewhere `Esc` closes a sheet or a question.

Inside a tab, a button takes the key the desktop gives what it does, read from the same key table:

- The feature tab: each of its buttons the key gerdr's feature tab presses it with (Ctrl+Enter approves, Ctrl+R restarts the agent, Ctrl+Shift+U sets up, …), as its `⋯` menu shows a row's.
- A file under review and Code review, as gerdr's diff has them: Approve `Ctrl+Enter`, Send back or Plan fixes `Ctrl+Shift+Enter`, Make fixes `Ctrl+Alt+Enter`, a comment on the whole file `Shift+C`, Clear review `Ctrl+Del`.
- An agent's tab: Compact `Alt+Shift+C`, the model `Alt+Shift+A`, the effort `Alt+Shift+E`, Auto-approve `Alt+Shift+Y`, attaching files `Ctrl+O`.
- Settings: Compare with the shared file `Ctrl+Alt+S`.

On a field, a button or a link only a key with Ctrl or Alt presses a button: the rest is typing, or that one's own Enter or Space. Nothing is pressed while a question is open. A key the browser keeps is left off. The desktop's row keys (Up / Down, Enter on the selected row, Del twice) have no web page to move on: Settings, Run and the consoles take the browser's `Tab` and `Enter`, and an agent's `Shift+Tab` stays the browser's, so its mode is a press.

Buttons have no keys on them: they show their labels, and their keys in their tooltips.

## Live

Each page keeps an event stream open (a server-sent event stream). The server draws the page's parts again when the flow changes, and at least every 10 s, and sends only those that changed. An open console is read again every second and an agent's tab every 2 s, as herdr says nothing of a change. What the flow says with no gerdr window open (a review posted, a feature shipped) comes as a message under the header, with its button. A page that was away (hidden, asleep, its stream cut, the web view restarted) or opened later in the same browser shows what was said meanwhile, the last five. A page whose stream ends opens it again, as long as it is open. The server holds at most 16 streams. While a page listens, the server stays linked to the flow daemon; a minute after the last one closes, it lets go.

## Phone connections in gerdr

While the web view runs, gerdr's footer shows a phone chip. The chip says "Web view" with a grey dot when no device is connected, and the phone's name with a green dot when one is ("Phone: pixel-8"); with several, how many ("2 phones"). A phone counts as connected for 15 s after its last request. A page that shows keeps its event stream open, which the server checks every 10 s, so a phone with gerdr open counts as connected, and one in a pocket doesn't.

Click the chip, or pick Phone connections in the launcher, to open the Phone connections dialog:

- **Web view**: the server, its port and how long it has been up. Stop, Restart, or Start when it's stopped. Start and Restart go through the `gerdr-phone` user service. A server started by hand can only be stopped.
- **One row per device** that has opened the page, the last to ask first. The row shows the device's tailnet name (`tailscale whois`), or what its browser runs on, whether it is connected or when it was last seen, whether it gets notifications, its tailnet address and its Tailscale login.
  - **Block** answers that device with 403 until you unblock it, and turns its notifications off.
  - **Notifications off**, while it gets them, stops sending it notifications. Its page shows Turn on again.
  - **Forget** takes the device off the list and turns its notifications off. It comes back if it opens the page again.

A device is known by the address `tailscale serve` passes on. Requests made on this machine without Tailscale aren't listed. The list is kept in `~/.local/share/gerdr/phone/devices.json`. If gerdr can't read it, the dialog says so, and the web view refuses every phone until the file is fixed or deleted, so that a blocked phone isn't let in.

## How it is reached

`gerdr --web [port]` serves the page on `127.0.0.1:8390` (or the given port); `gerdr --phone` is the same. It runs on its own and opens no window.

It needs no gerdr open on the desktop. It reads the features from the flow daemon, and starts the daemon if none runs. A press goes to the daemon as the same command the desktop sends. Every stage page button works without it, picks, marks, the text a button asks for and sending a file back included. What a desktop asks first (Start over, a fresh agent while one works, approving with comments unsent) the page asks. Agents' asks, side questions, compacting and a reply held for it, and the models read from an agent's CLI work with no desktop too. What still needs gerdr on the desktop is what opens a window or a terminal (the sandbox's app windows, shell and terminals, Open to network, a file in Zed), picking what the sandbox runs, and another machine's sandbox pages; the page says so where it offers them. A reply held for a compact while a desktop runs the project comes back, if it can't go, in the desktop's chat. After you update gerdr, restart the web view too: it won't use a flow daemon of another build. Nothing outside the machine can reach that address. `tailscale serve` puts it on your tailnet over HTTPS, so only your own devices reach it.

The server answers only requests for `localhost`, `127.0.0.1` or a `*.ts.net` name. A web page that points a name of its own at your machine gets `421`. A press must carry the `X-Gerdr: phone` header, which only the web view's own page sends. A form on another site can't, so it gets `403`.

Anyone on your tailnet can press buttons and type to your agents, and an agent can run commands on your machine. Keep the tailnet to your own devices.

## Set up the desktop (once)

1. Install Tailscale and sign in:

   ```sh
   sudo dnf install tailscale
   sudo systemctl enable --now tailscaled
   sudo tailscale up
   sudo tailscale set --operator=$USER
   ```

2. In the Tailscale admin console, under DNS, turn on MagicDNS and HTTPS certificates.

3. Run the web view as a user service. Save this as `~/.config/systemd/user/gerdr-phone.service`:

   ```ini
   [Unit]
   Description=gerdr web view

   [Service]
   ExecStart=%h/.local/bin/gerdr --web
   Restart=on-failure

   [Install]
   WantedBy=default.target
   ```

   Then start it:

   ```sh
   systemctl --user daemon-reload
   systemctl --user enable --now gerdr-phone
   ```

   Its log: `journalctl --user -u gerdr-phone`. `install.sh` restarts it, so it runs the new binary.

4. Put it on the tailnet:

   ```sh
   tailscale serve --bg 8390
   ```

   `tailscale serve status` prints the address, like `https://desk.tail1234.ts.net`.

## Set up a phone (once)

1. Install the Tailscale app and sign in with the same account.
2. Open the address from `tailscale serve status`.
3. Add it to the home screen. It then opens full screen, like an app.
   - iPhone: Safari, Share, Add to Home Screen.
   - Android: Chrome, the ⋮ menu, Add to Home screen (or Install app).

## Limits

- Only this machine's features and agents. Agents running on another machine aren't listed. A feature another machine writes can't be acted on from the phone.
- The text a button asks for goes as one line: line breaks written in its sheet become spaces. A reply to an agent keeps its line breaks.
- A new feature can't link other projects or pick its base branch: it starts from each repository's default, as the dialog's would.
- A stage's agent card takes its model and effort typed: only an agent's page lists them.
- An agent's chat shows its last 80 items. A long tool output shows its end, a long edit its first 120 lines.
- At most 10 phones get notifications.
- A feature at Manual test doesn't show what it waits for.
- A sandbox on another machine shows no page links: open them on the desktop, which relays its ports.
- The Ship sheet doesn't say what would stop in the feature's workspace: a desktop reads its tabs.
- The flow daemon keeps its last 20 messages to the web view, and forgets them when it stops. A browser that never had a gerdr page open shows none said before it opened one.
- Notifications need a running gerdr, and only come while you're away. What happened in the 2 minutes after you left comes up to 2 minutes late.
