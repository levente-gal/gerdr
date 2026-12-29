# gerdr UX conventions

Rules every panel, popup and dialog follows. When a new surface needs a key
or a look, take it from here; when a rule has to change, change it here.
`docs/feature-checklist.md` lists where new features tend to break these
rules, for reviewing a branch before it merges.

## Keys inside panels and popups

| Key | Meaning everywhere |
| --- | --- |
| Esc | Step back one level: clear the query, then leave a sub-mode (search, comment, rename), then close. On the feature tab it folds the repository rows first. On a feature's Code review page, where its review is laid under the rail, it gives the rail the keys: Enter, Tab, Down or a press on the review gives them back. The footer hint reads "clear" while there is something to clear, "back" where it goes back to a page, "close" otherwise. Esc never saves and never throws away: a note or comment being written (on a card, in a diff, on the criteria strip, in a dialog) is put away as a draft, unsaved, and the next one opened on the same card, lines or criterion goes on with it; the footer says "keep draft" then. Enter saves it; Ctrl+Shift+Del (or a Discard button) throws it away. A comment written in a dialog (one of the user's own, an issue on Manual test) has the same Save and Discard buttons as one written inline; a dialog deciding an item keeps Cancel, which keeps the draft as Esc does. A commit draft is kept too. Only a line edited in the project settings is left as it was. |
| Enter | Do the selected row's main action. On the feature tab's page of a done stage it goes to the current stage: it never undoes a done stage. On Manual test's page, with criteria left to try, no sandbox running and one to start, it starts the sandbox (Start sandbox…, then the page's primary); else it goes to the criteria. On a pull request's review, Enter on its current stage moves it to the new head GitHub has (Update to new head, back to AI review; refused while its checks fail) while there is one, and finishes it, asking, once it was merged or closed. A review starts with Verify done, by its CI (ADR 0012); code changed here goes back to Verify where its fixes are made here (ADR 0031). |
| Up / Down, PgUp / PgDn, Home / End | Move the selection. Ctrl+J / Ctrl+K also move it. Ctrl+N / Ctrl+P never move it. Where there is no list to page through, PgUp / PgDn scroll a page (the feature tab's stage page). |
| Tab / Shift+Tab | Next / previous focus area or form field. Shift+Tab always goes the other way. In an agent's chat, which has no focus areas to go between, Shift+Tab switches the agent to its next mode, as the agent's own key does. In a feature's code review: between the file list and the diff; a key the list doesn't take goes to the diff, and the keyboard with it. In the inbox and the worktrees panel, Tab shows this workspace's rows, or all of them; writing a todo, it links the todo to the next workspace. In a launcher, it goes along the category chips. |
| Left / Right | Move along a row of choices laid out across: the feature tab's stage rail (previous / next stage's page; Up / Down step it too), its repository strip, the buttons of an unfolded repository row, and the review dialog's Reviewer row. On a criterion of a feature's Manual test page, as on a tree's row: fold it to its line / open it to its steps (also its chevron). On a card of a review page (AI review's findings, Plan review's suggestions, comments) the same: fold it to its line / open it, kept while the panel lives, over what selection and its decision would show. |
| Ctrl+PgUp / Ctrl+PgDn | Previous / next item of a set shown one at a time: the feature tab's previous / next feature (its ‹ › buttons), the machines panel's Machines and Placement, the AI work stats' next or previous tab (Features, Agents, Checks), the project settings' pages. |
| Ctrl+N | New / create (project, feature, branch, todo). |
| Ctrl+O | Open (in a tab, in the browser, the file; on a Plan review suggestion's card, the first code it cites, in Zed; in the AI work stats, a run's kept transcript (a Cursor chat's messages) or a check's last failure log, as text in the select and copy viewer, whose Esc goes back to the stats as they were; in an agent's chat, the file picker, its files attached to the reply, as its Attach button does). |
| Ctrl+Shift+O | Open the selected row's page where Ctrl+O already opens a tab (feature tab: a repository's pull request, Verify's evidence once a run of its checks wrote it, or a fix plan already sent; else, on a pull request's review, that pull request on GitHub, its card's Open pull request). On the Ship page: the plan of a resolution of conflicts (in its review: Ctrl+Enter resolves as planned, Ctrl+Shift+Enter sends it back to its agent with the comments), or the selected repository's pull request. In the inbox, on a pull request: its review in gerdr, started if it has none (the GitHub card's chip menu says Start review / Open review). In an agent's chat: the review of the picked plan card, or of the plan the agent waits on (its "Review" link). |
| Ctrl+Alt+F | In the inbox, on an issue or a todo: start a feature from it (its Start feature button). An issue's text is read first, and an issue on the team's tracker (`.gerdr/team.toml`) is taken: assigned to the user and labelled taken, refused when a teammate holds it. The new feature dialog opens with its title and says where it came from; the feature keeps the issue (its pages' Issue button), its Discover starts on the issue's text, and merging a GitHub issue's feature closes it. The inbox also lists the team's issues no one holds that carry its ready label, said "ready". |
| Ctrl+E | Edit (settings, a todo, open the file in the editor, an AI review finding's fix, a Plan review suggestion's change in a dialog; on the feature tab's Build, Verify and Manual test, the project's settings, at its setup commands, checks or sandbox commands; in the project menu, a project's settings). On the Ship page: the summary, in Zed. |
| Ctrl+R | Refresh / reload (feature tab: start the selected stage's agent afresh, Build's too, but not while a fix round is open, as its agent is told the round's step; the AI work stats: draw its stats again from the kept files, then read them). On the Ship page: write the summary again. In the repos panel's diff it is the panel's refresh; in a worktree's diff it reads the worktree and Git status again; in a commit's diff and a feature's code review it does nothing (`U` does an edit undone again). |
| F5 | On the feature tab's Ship page: read the Ship check again now, fetching origin too (also its Check again button). It reads on its own every few seconds while the page shows, origin every few minutes. |
| c / Shift+E | In any diff, `c` comments on the lines at the cursor (on a file's header, the whole file) or edits the comment there; Del, pressed twice, deletes it. On an AI review finding, in its diff: write or edit the user's comment on it, in the row editor under it / edit its fix. On AI review's page `c` does the same in a field on the focused finding's card, Shift+Del deletes the comment, Ctrl+E edits the fix; a dismissed finding's comment can still be written, changed and deleted, its fix not. On a card of a comment left in the diff, `c` and Ctrl+E edit it in a dialog. Off a reviewer's card `c` adds a comment of the user's own. Plan review's suggestions take the same keys, on their cards on the page and as flags in the plan (its Review in plan tab): `c` writes the user's comment, a question's answer (Shift+Del on the page deletes it), Ctrl+E on the page and Shift+E in the plan edit the change in the user's words, which is accepted with it; off a reviewer's card, `c` adds a suggestion of the user's own in a dialog, its title on the first line. Once a card has the user's comment, its Comment button says Edit comment (Edit answer on a question) in the same place, so no button beside it moves; the comment's own card keeps Delete. In a diff or the plan the footer lists what the flag's buttons do, in their words (`f` accept, Del reject…, Shift+E edit change…). On a feature's Manual test page, and on the criteria strip over its sandbox, `c` adds an issue of the user's own on no criterion (its button Add issue…), in a dialog: a row after the criteria, open until marked done (Space; `f` makes it not done again), Ctrl+E edits it, Del deletes it (arming first, with an Undo). |
| Shift+C / Shift+F | In a feature's diff: add a comment on no line or file, listed first as General comments / mark every undecided finding to fix (Shift+F also on AI review's page; on Plan review's page it accepts every open suggestion, a question with no answer staying open). On a file under review, Shift+C comments on the whole file. |
| Ctrl+Shift+R | On the feature tab: show the selected stage's agent, done stage or not, or go back to its chat in a new tab once its tab is closed (Claude Code and Cursor; Ctrl+R starts afresh). On a later stage's page, while work sent back to the Build agent is under way, it shows that agent. |
| Ctrl+Enter / Ctrl+Shift+Enter | The panel's finishing action: commit / commit and push (repos), create (branch menu), approve / send back (a file under review; Verify's evidence is only read, so there it says so and does nothing); approve, also from anywhere on the feature tab's stage page (the stages, the cards, the repositories) while its brief or plan is ready for review (its "Approve" button on the file card; comments left on the file ask first); approve / plan fixes for the comments (a feature's diff at Code review; on its page, also the buttons at the right of the line under the rail, which says what comes next. Approve is greyed, saying what holds it up, until nothing does, then it is the one to press; Make fixes, the plain button beside Plan fixes and greyed with it, makes them with no plan on Ctrl+Alt+Enter, as Ctrl+Enter approves there); make the fixes with no plan / plan them first (a feature's diff and AI review page; Plan fixes is the primary there, Enter included, and Make fixes the plain button beside it, wherever Plan fixes is and greyed with it until every finding is decided. What the user wrote goes as written; while there is some, the page says Plan fixes lets them check the agent read it right. Plan fixes is Ctrl+Shift+Enter on every page and in every diff, Make fixes Ctrl+Enter, but at Code review); make the fixes with no plan / plan them first (a feature's Verify page once its checks failed, also off its check cards); make the fixes with no plan / plan them first (a feature's Manual test page, while failures wait to be sent, the user's own issues too: Manual test alone makes them with no plan, for quick prototyping; with none waiting, Ctrl+Enter marks passed, which issues still open refuse; once fixes it asked for changed the code, mark passed takes the feature back to Verify, then AI review and Code review of the changes, then Manual test again with what it found kept, but for passes of criteria the fixes' agent said they changed, which are untested again and say so); fresh agent / keep this agent (a fix round's next fix group, while its agent is full: on the page of the stage that asked, as the ask that pops up in the feature's workspace, Esc there leaving it to these); make the fixes / send back (a fix plan, in its review; Ctrl+Enter also on the page of the stage it came from, and again once its agent stopped with fixes left, when Send back is gone. A fix plan already made is only read, and no key sends it again: its card's quiet "Send … again" button does, only while the stage has nothing new to send and isn't at work: its agent writing or Verify's checks running); write the final plan, or use the plan as it is / ask the reviewer about the user's comments (Plan review's page and its Review in plan tab: while suggestions are still to decide, Ctrl+Enter stays and says how many). On the file of a done stage, which is only read: go to the current stage / reopen the stage, as on its page in the feature tab (Ctrl+Shift+Enter there), until the stage after it has made something. On someone else's pull request's review nothing goes to an agent: findings marked to comment, Code review's comments and Manual test's failures wait for the review on GitHub, so Code review's Ctrl+Enter approves with comments left, and Manual test's marks it done once every criterion is tried, failures and all (Mark done); Ctrl+Shift+Enter says where they go instead. On a pull request's review's Ship page, Ctrl+Enter approves it and Ctrl+Shift+Enter requests changes, each asking first and posting one review to GitHub (someone else's only: GitHub takes neither of one's own; Approve is refused while its required checks fail); Enter is Ship while a step ticked there is left (the fixes pushed to the pull requests' branches, their merges on GitHub, the own repositories' steps; ADR 0032), then comments while something waits to be posted, finishes once a review went or fixes were made here, else approves; Finish is offered only once no step ticked is left; Ctrl+E edits the review's own text (`review.md`). A submitted review leaves it open for the author's next commits. While a pull request a feature opened waits on GitHub, its card stays on the Ship page and names the checks that fail. On one's own feature's Ship page, while checks fail on the pull requests it opened (the failing card's Fix CI / Plan CI fixes, "Fix all CI" with several failing): have the Build agent fix every failing check in one round / plan the fixes first; Plan CI fixes is then the page's default, Enter included, as Resolve is over conflicts, and Fix CI the quiet button beside it. A shipped feature opens again at Ship for it; the fixes take it back through Verify and the reviews, and Ship's Push then updates the pull requests. Not offered while fixes made since the push wait for Push, or while a fix round is open; Ship waits for that round. When shipping stopped short (a push or pull request refused, a squash that failed, a base that didn't push), the Ship page's "Shipping stopped" lines say why and when, kept until Ship runs again, with Plan fix and Fix directly under them; with no CI to fix, Ctrl+Shift+Enter / Ctrl+Enter press them. A git hook here refusing the code goes to the Build agent as a fix round asked by Ship (back through Verify and the reviews, as CI fixes do); anything else goes to an agent of the feature's own, told what failed and where git's full output is, which proposes and waits for the user's go in its chat when planning. A repository squashed into its base here with its push unticked says "merged into dev here only: not on origin" on its card, as does the Ship check, and its card has Push dev…, which ticks that push and asks to ship it (from the keyboard: Space on its row, then Enter); pushed by hand, it reads as shipped. A commit hook that changed the squash as it was committed is said in a toast and the feature's log: as a reformat when only spacing, line breaks, commas and semicolons differ, else as a warning naming a file. |
| Ctrl+Alt+Enter / Ctrl+Alt+Shift+Enter / Ctrl+Alt+E | On the feature tab's Ship page of a pull request's review with own repositories (ADR 0032): have the Build agent fix the checks failing on their pull requests / plan those fixes first (else, their shipping stopped, fix why directly / plan it), and edit their summary, the body of their pull requests. The review keeps Ctrl+Enter, Ctrl+Shift+Enter and Ctrl+E for itself. Enter is Ship while a step ticked is left: the pull requests' fixes pushed, their merges, the own repositories' steps. |
| Ctrl+Shift+V | In a feature's file's tab: go to the next of Preview, Review and Split (a list of changes has its Review only). Split, the two side by side, following its edits and caret and scrolling together, is there only on an output 1400 px wide or more. A new tab of a brief, a plan or any file to read opens on Preview, where it is commented on as drawn; pressing its button again only switches to the open tab, keeping what it shows. What Review can do Preview can too, but what only makes sense on the source text: over its page it keeps Review's title row with the same buttons (Comment on file, Send back, Approve), the one to press filled at the right; the caret's block has the buttons Review puts on its cursor's lines (Comment, filled, and Copy) at its right, gone while a comment is being written. A comment's card on the page is written on as in Review: a press on the user's own comment opens it to edit (one frozen or sent, and an item's, only take the caret); in the one being written, the press, Shift+press, double and triple press and a drag place the caret and select; its card has Review's buttons (Save, Discard, Delete; Edit and Delete on a comment on a finding; Fix, Reopen, Dismiss on a finding), and a press off it keeps it. In Split it is written in the pane it shows in. `/` searches the page (see Ctrl+F or /). Only selecting the page's text by the char and `*` / `#` stay Review's. In Preview the comments show as cards under the block they are on (on the whole file or on lines gone, at the top); Up / Down and j / k take the caret block by block (a code block's or table's lines one by one, and each comment), `c` comments on the block, V selects on. In Split each pane shows the comments written in it as cards and the other's as a dim dot (on the page) or a marked line (in the review); the pane pressed on last has the keys, the page with an accent edge. While a comment is being written the mode and the pane stay, so its draft never moves between panes. Esc goes back to the feature tab and closes the file's tab, unless a comment is being written in it. |
| F2 | Rename. |
| F10 / Shift+F10 / Menu | On the feature tab: open the header's `⋯` menu (Start over…, Set up again, Commands…, a stopped sandbox's Remove sandbox…, Open tab, Copy path, Stats, New feature…, Abandon), its first row picked; Up / Down walk it, Enter picks, Esc closes. In the project settings: open the selected row's menu. |
| Shift+F2 | In the project menu: change the selected project's id in place (also its row's "#" button; not the shown project's). Its folders and the records naming it move with it, all or none, and an Undo toast changes it back. One still running asks to be stopped first. Refused while it has a sandbox, work running on another machine, its home setup at work, a program on its folders, or a project file changed outside gerdr. Other machines show its features again once they use the same id. |
| Ctrl+S | Switch to / check out a branch (repos, worktrees). |
| Ctrl+Shift+S | Squash a worktree into main, asking for its commit message first (Enter squashes, Shift+Enter breaks the line); git runs in the background, no editor opens. |
| B / L | In the dialog checking a worktree's branch out in main while the worktree has untracked files: Bring along / Leave behind (its buttons). Files main already has something at stay either way. |
| Ctrl+D / Ctrl+U | Half a page down / up, as vim's: in a diff and in the select and copy viewer. Nothing else: Enter opens a worktree's diff, Alt+1 the repos panel's Diff tab. In a text field, the project menu's query too, Ctrl+U deletes back to the start of the line. |
| Ctrl+M / Ctrl+Shift+M / Alt+M / Ctrl+Alt+M / Alt+Shift+M | Take a branch's base in: merge it / rebase onto it (repos panel: the default branch, merged into the one checked out or rebased onto; Alt+M / Alt+Shift+M a branch picked in a menu). On the feature tab's Ship page, the selected repository's (else the first card's that offers it; also its card's text buttons): merge the base in or rebase onto it, asking, then back to Verify; with conflicts, Ctrl+M (Fix) has an agent resolve that repository's (as planned, once a plan is written) and Alt+M (Plan) has it plan the resolution first. Every repository's at once sits under the Ship check, outlined: Ctrl+Alt+M merges the base into all that are behind with no conflict (asking once, one toast), else has one agent resolve every repository's conflicts; Alt+Shift+M has it plan those first. One take on conflicts at a time: while it runs, no card offers Fix or Plan. Rebase is offered only on a branch without merges. A squash held up as the branch took in commits of origin's base that the base here lacks gets the card's primary "Pull <base>" instead, which fast-forwards the base (Ship…, pressed, asks to); Ship… is no default while anything stops it. Conflicts with origin's base show in the Ship check too, not as "Ready to ship". The Ship check lists what fails first, each saying its way out, then on one line the named checks passed (checks passed, review done, base current, no conflicts); while an agent takes on conflicts, Ship waits for it and is no default. Shipped through a pull request, Ship says "pull request open, not merged yet" until GitHub merged it, and what comes next (Remove worktree and branch); undoing everything it shipped makes Ship to do again. |
| Alt+R | On the feature tab's Ship page: run the selected repository's failed GitHub Actions runs of its pull request again on GitHub (its card's Rerun failed; else the first card's), then read its checks again. A base shipping pushed has its CI on the page too, for two days after the push, worktrees gone or not: the Base CI lines say per repository what ran on the commit pushed (failed by name, running, passed, or that it couldn't be read), and the Rerun failed under them runs its failed Actions runs again, by the same key. Checks of other apps are run again where they ran. On its Verify page: the checks that failed. In the repos panel: retry what failed in the last batch. Alt+R always runs again what failed. Prefix, then Alt+R is another key: it reloads the project files. |
| Alt+Z | Undo, asking first: the last batch (repos panel); on the feature tab's Ship page, the selected repository's last step that ran (else the latest of all; also the Undo button on its row): close its pull request, delete its pushed branch, take its squash off the base. What went to origin's base has no undo, nor does a push or pull request once GitHub merged it. Off the rows, Alt+Z also undoes what followed shipping when that is the latest, as the Afterwards rows' Undo button does, without asking: a closed workspace opens again with its Zed, app and file tabs (terminals don't come back), and removed worktrees come back on the commits they had, set up again. The toast saying either happened has the same Reopen / Restore button, and both launchers (Find and switch, Run) list "Restore the worktrees of …" while they can come back, "Restore …" for an abandoned feature, and "Reopen …" for a closed workspace whose worktrees are kept (while it isn't open), the project's history, newest first (also the Features heading's right-click History…); with no feature open, Prefix then Shift+F offers those rows beside New feature. Shipping or finishing a feature stops what it runs: its agents, checks and sandbox, here and on other machines. Its workspace stays open (a retro starting as it ships, `workflow.retro = "auto"`, closes the other tabs, keeping the feature tab); its Ship page keeps a "Close the workspace" row with a Close button (asking while something runs), the page's main button unless a retro waits for review. Closing a done feature's workspace any way (that button, the sidebar's ×, its menu, the close key) is kept the same: its toast's Reopen, the Afterwards row's Undo and the launchers' "Reopen …" bring back its file and app tabs (a closed terminal doesn't come back, and with only terminals closed there is nothing to reopen). The Ship confirm, and Finish's, say what follows: the worktrees and branches go, or the other tabs close for the retro, naming what runs there and stops. |
| Prefix, then Enter | Send the prompt of the stage agent waiting in the focused pane (also the arrow on its pane's bar, and Send prompt on the stage's page). A stage's agent starts on its prompt; one waits only when checks ran on the code as it opened (a fix plan doesn't: it only reads the code), or its line couldn't be typed. |
| Prefix, then E | Show the focused agent pane as a chat in its place, or its screen again (`toggle-chat`; also the Chat / Screen button on the pane's bar, and "Show as chat" / "Show screen" in its right-click menu). Every pane herdr finds an agent in has it, whoever started the agent. The agent runs on as it is: hiding the chat never stops it, closing the pane drops the chat with it, and one shown comes back shown after a restart (its draft doesn't). While the chat has the keys: J / K, Ctrl+J / Ctrl+K or Down / Up pick the next or previous item, Space or Enter folds or unfolds it, G / Shift+G (or Home / End) go to the first / last item (the last follows new ones; while the list is scrolled up from its end, a ↓ button at its foot does the same), while it is scrolled up past one of the user's own messages, the last of them stays at its top, three lines at most, and a press on it goes to that message (the phone's agent page has the same, found by its first words in the pane's output), PgUp / PgDn scroll a page, Y or Ctrl+C copies the item (the text written, the agent's words, a tool's input and output, an edit's change), I or any character goes to the reply box, the character typed into it. In the reply box Enter sends it, its line breaks kept, as if typed in the pane (refused, the draft kept, while the pane's shell is in front or the agent is paused), Shift+Enter breaks the line, Esc goes back to the list keeping the draft, Ctrl+Shift+Del discards it. Once Claude Code's turn ends, what it suggests saying next (the grey text in its own reply box) shows in the empty reply box, and Left, from the list or that empty box, fills it in to send or change; it goes as the agent works again. On the phone it shows over the empty reply box, and a tap fills it in. A reply that starts with `/` and has no space yet shows the agent's commands over the reply box, the best match picked: its built-in ones and those of its command files, skills and plugins (Claude Code, OpenCode, Cursor, Codex, pi, Antigravity CLI), filtered as the name is typed. While it shows, Enter sends the command picked, Tab fills it in to add to it, Down / Up (or Ctrl+J / Ctrl+K) pick, Esc closes it keeping the reply (typing on opens it again), and a press on a command fills it in. The phone's reply box offers the same commands as a list to tap. The reply box is one card: the files attached, the words, and a row of the agent's buttons (from the left its modes, model, effort, Auto-approve and Attach; from the right Send, Compact, Side questions and how full its context is; when narrow the context goes first, then the modes, Side questions, Compact, the effort and the model). Side questions (`/btw …`) asked in the agent's session (gone with it, on `/clear` or `/new`) show as cards in the chat where they were asked; a pane wide enough lists them right of the chat, the latest first, and a click on one goes to its card; a narrower one has Side questions in the reply box's row instead, which opens their list as the model's list shows. An answer's tables, drawn with pipes or box lines, show as tables. On the phone, the agent page's ⋯ menu (in the page's head, in reach however far it scrolls, as every phone ⋯ menu is) has Show screen / Show chat first (the phone's only Chat / Screen switch), then lists them by question; a tap shows that one's card. The card shows a new side question's answer once: Hide keeps it hidden on that phone, the page reopened or reloaded too. The agent's modes show as a segmented choice, the one its screen shows lit (Claude Code: Auto, Manual, Edits, Plan; OpenCode and Codex: Build, Plan; Cursor: Agent, Plan, Debug, Ask; Antigravity CLI: Auto, Plan, Default, Edits; one of the user's own, as an OpenCode agent, after them; pi has none). A press on one switches the agent to it: gerdr presses the agent's own Shift+Tab, a press at a time, until its screen shows that mode, and says so when it doesn't get there. Shift+Tab, from the list or the reply box, steps to the next mode. Neither goes while the agent waits on the user or is paused. The phone's agent page has the same modes under its reply box, a tap switching as a press does. Every chat shows the model its agent runs on right of the modes, and right of it the effort it reasons with (Cursor's effort is part of its model's name: none there). A click on either, Alt+Shift+A (model) or Alt+Shift+E (effort) opens a list in the waiting panel's place, alike for every agent. Claude Code's and Cursor's models and every agent's efforts (the levels its model has) are gerdr's own list: Down / Up (or Ctrl+J / Ctrl+K) move its arrow, letters search it and BackSpace takes one back, Enter or a click picks, Esc clears the search, then closes it; the one picked is typed to the agent as its `/model <id>` or `/effort <level>`, which both keep as their default for new chats (Claude's `max` only for this session). An effort for Codex, OpenCode or pi is picked in the agent's own menu by gerdr: Codex's is the second step of its `/model` menu (gerdr presses Enter on the model it is on there), OpenCode's its `/variants`, pi's its `/thinking`. Codex's, OpenCode's, pi's and Antigravity CLI's chats show there the model their screen says, and a click or Alt+Shift+A types their `/model`: the menu each opens shows in the waiting panel's place as gerdr reads it off the screen, its rows to click (gerdr moves the menu's arrow onto the row, then presses Enter), with Esc, Up, Down, Enter (and Left / Right for the effort slider of Antigravity's model menu) as buttons. While it shows, every key of the chat goes to the agent's menu: Down / Up (or Ctrl+J / Ctrl+K) move its arrow, Enter picks, Left / Right move Antigravity's effort slider, letters type its search and BackSpace takes one back, Esc closes it (Antigravity clears its search first); a `/model` typed in the pane opens it in the chat too. The phone shows the same menu over its reply box: rows to tap, a search field typed into the agent's own, and Close. While the agent waits on the user, its last screen rows show above the reply box with its keys as buttons (Esc, digits, Up, Down, Enter): they reach the agent only by those buttons. While the agent asks the chat itself first (through gerdr's hooks: Claude, OpenCode), a card takes that place: the tool and its one line, then Show screen, Deny and Allow (rightmost); the chat's pane bar says "your turn". Ctrl+Enter allows, Ctrl+Shift+Enter denies, from the list or the reply box, and Alt+Shift+I (or a press on its row) shows or folds what it would run. An ACP agent (Cursor's ACP, Grok) names its own answers, and the card offers them all in its words and order in place of Deny and Allow: Show screen leftmost, the one allowing once rightmost as the primary ("Yes, proceed"), the others between ("Yes, and don't ask again for bash commands", "No, and tell Grok what to do differently", …), each cut short to fit. Those that don't fit fold into "›", which lists them all in the waiting panel's place (Enter or a click picks, Esc closes). Alt+Shift+1…9 pick them by their place from the left, Show screen not counted, and the footer names each; Ctrl+Enter still allows once and Ctrl+Shift+Enter refuses once. Refusing once, where the agent asks what to do instead, puts the keys in the reply box. The phone's card has the same answers, one under another, the primary last. A plan (Claude's, Cursor's, Codex's) has "Review" under its card, and under the plan ask's peek; it, or Ctrl+Shift+O, opens a copy of the plan in a file's tab of the pane's workspace, Review and Split as a feature's plan has, to comment on its lines: the plan itself is never changed there. Ctrl+Shift+Enter (Send back) sends the comments: while the agent waits on that plan, its ask is denied with them as why, so it stays planning and writes the plan again; else they go in a file a line to the agent names (refused, the comments kept, while the agent waits on a menu of its own; Cursor's and Codex's plan menus are left to keep planning first, as any line does). Ctrl+Enter (Approve) allows the plan it waits on, as Allow does; with nothing waiting it says so. Enter there opens no Zed: the tab holds a copy, not the agent's file. Esc goes back to the chat. The tab isn't brought back after a restart; its comments are, as the review opens again. The card waits while the chat is out of sight (Show screen, the chat closed, another tab, a panel over it) and shows again with the chat, for ten minutes: the agent's own prompt asks beside it all along (Claude, OpenCode, Cursor). Codex shows no prompt of its own while it waits on the card, so its asks go back to its prompt once its screen shows (Show screen, or the chat closed, in the tab in front with no panel over it); elsewhere out of sight they wait as the others do. Claude's questions (AskUserQuestion) come on a card of their own, one question at a time: a tab per question (checked once answered) when it asks several, a radio or check box row per option with its description, and a last row Other with a field for one's own words (typing in it picks it). From the list, 1–9 pick or tick option n, Up / Down move between the rows, Space picks or ticks the row, Left / Right show the question before or after, Enter goes to the next question and on the last submits the answers (Submit waits for every question's answer, and Enter shows the first without one), Esc (or Answer in terminal) gives the questions back to Claude's own menu; on Other the keys write its words, and Esc goes back to the options. A pick of one option goes on to the next question by itself; ticks never do. Nothing reaches the pane till Submit, and the questions wait ten minutes, out of sight too. On the screen's own menu, a press on a choice presses its digit (Up first while its arrow is on the own-answer row, where a digit would be typed), and a press on that row puts the keys in the reply box. Tools its hooks say run show as running rows at the list's end until the transcript has them. A press on an edit's path opens the file in the workspace's Zed. |
| Prefix, then Alt+Shift+V | Open the menu of the active workspace's Checks group (`checks-menu`; also a click or right click on the group's row; without checks a toast says "No checks here"). The group is one row among the agent rows, placed by its most pressing check: its chevron, its mark (a spinner while a check runs or waits, else the worst: failed, interrupted, passed), "Checks", how many there are (muted), how many ran (green) and failed (red, only when any did); the words go first when narrow. It starts folded; its chevron, or Fold / Unfold first in its menu, folds or unfolds it, kept in the workspace's record ("Fold all workspaces" leaves it). Unfolded, its check cards follow it in the config's order. The menu lists each check: Enter or a click shows its pane, its "×" or Del dismisses it as its card's "×" does (the menu stays open; one still running asks first), Shift+Del or "Dismiss all" dismisses them all, asking once only while any runs. The same comes from the group's "×" (shown under the pointer, as an agent row's), and from "Dismiss N checks" ("…" while one runs, off with none) in the right-click menu of the feature's workspace row and of its feature row. A dismissed check comes back when Verify runs it again. A folded workspace's count counts the group as one row; "Needs you" still lists each failed check. |
| Prefix, then U | Open the AI work stats, or close it again: what the features' AI work came to, by feature, by agent and model, and by check, for the open project or all of them. Over a feature's tab it opens on that feature in detail (also the tab's Stats button), and Esc goes to the Features list. Tab and Shift+Tab go between its tabs, its scope and its list, Left / Right pick the tab or scope that has focus, Enter on a feature shows its stages, runs, fix rounds and Verify runs (Esc goes back), its Kept column says what its AI work takes on disk, Shift+Del or its trash button deletes that after asking (never a bare Del: it is the feature's only record), and Ctrl+C copies the row. Nothing kept yet, stats still being built from what is kept, a read under way and a read that failed each say so in place of the rows; Enter during a read acts once the rows come. |
| Prefix, then . | Open the shown project's settings, or close them again (also the launcher's "Project settings" row, and the project menu's Settings button or Ctrl+E for the selected project's). Its pages are down the left: Features, Repositories with a page for each under it, Sandbox, Project and Shared file. Features has first, for each stage that starts an agent or runs on a machine, its agent, the skills its agent is told to use and its machine, down a line in the stages' order: a click on one of the three opens its own menu, Enter on the row one of all three. What is not set is grey, saying what it comes to ("Codex (not Build's)"). Under the heading "How features end" come how features ship, their retro, how long a check can run, typed as "15 minutes", and whether Build's agent reviews its own code; Up and Down step over the heading; Sandbox and Project show each list under its title, whose Add (Enter on it) adds to it. Up / Down move, Tab goes between the pages and the list, as Left and Right do; on the pages Up / Down pick one. Enter or a click on a row opens a menu of what it can be, the one in use ticked, turns a switch, or edits a line in place: there Enter saves, as does leaving it, and Esc leaves it as it was. A change saves at once, its toast offering Undo, and a skill picked leaves the menu open to tick more. Repositories lists them, and Enter on one opens its page: where features start from, whether they can change it, and its checks, setup, sandbox and cleanup commands and files to copy, a line a row under each list's title, whose Add (Enter on it) adds one. Every list shows, in the same order; one with no lines says "none" and what it is for, in grey. An empty list in Sandbox and Project says so too. A line's Run and `⋯` buttons are its menu's. F10 opens a row's menu: Edit, Run now (the start commands; a check, a setup or a sandbox command, in a tab in its repository), Move up, Move down, Remove, and Take or Port for what differs from the shared file. Del, pressed twice, resets a row that has a default (a stage's three settings at once, a repository's base branch) or takes a row out of its list; the footer says which. `/` or Ctrl+F finds a setting in every section; picking a page leaves the search. The Shared file column (at a form row's end, "shared: …") has the shared file's value where it differs, cut short: "shared now: …" when the team changed it too, else `same`, `not in file` or `never shared`; on the Repositories overview only `same`, `differs` or `not in file`. A row's menu says the file's value in full, and with a team change what it was and yours too. It marks a repository's row only for what differs of that repository, while Take and Port change the whole setting, so they name every repository they change ("Port checks (api, web) to shared"). Ctrl+Alt+S shows, in place of the rows, the shared file against what porting all that differs makes of it (without a file, what Share would write), only read: Up / Down and PgUp / PgDn scroll it, and Esc or Ctrl+Alt+S go back to the row it was opened on. Shared file, named with how many differ ("Shared file (3)"), lists only those, under "Team changed this: take it?", "You changed this: share it?" and "Only you have this", each with yours and the file's and a word on it from its text alone ("check before sharing: it may hold a secret" for a `.env` path or a key, token, secret or password; "only works on this machine" for a path of it; "names a machine" for a saved machine's name); then a line on what is never shared, and "Port writes .gerdr/project.toml; you commit it." Enter opens a row's menu: what porting it changes in the file, then Take shared and Port, and for one only yours, Remove yours, as Del does. Without a file, it offers Share, which writes one. A feature's own pick on its page goes over them; its `⋯` menu's "Use … for <stage> in every feature" makes its pick the project's. Esc closes. |
| Prefix, then Alt+N | Start a feature: open the new feature dialog (`new-feature`; also Prefix, then Shift+F with no feature, the Features heading's New feature, and the launcher's New feature row). On a web page it opens the New feature tab of the workspace shown. |
| Prefix, then Alt+A | Pause every agent on this machine, in every project no other gerdr shows (also the launcher's "Pause all agents" row), or let them all go on while some are paused ("Resume agents", the footer chip's and the toast's Resume button). A paused agent stops where it is: its pane's shell and everything under it are stopped (SIGSTOP), the shell first so it never takes the terminal back, and go on (SIGCONT) the other way round. Its pane bar says "paused", and the footer shows "N agents paused" until resumed, after a gerdr restart too. Agents on other machines go on. While paused, gerdr judges no paused stage agent, presses no Enter again on a line typed to one (it takes it once it goes on), and starts no stage agent: it says so, with a Resume button. Pausing asks nothing, as nothing is lost. |
| Prefix, then Alt+= / Alt+- / Alt+0 | Draw everything 10% bigger, 10% smaller, or at the monitor's own size (also the launcher's "Make everything bigger" / "Make everything smaller" / "Draw everything at the monitor's size" rows). The chrome and the panes' apps grow together, as on a monitor scaled up, from 50% to 300%. Kept as `[ui] zoom` in the settings file; a toast says the size. Ctrl as in browsers is not used: Ctrl held from the prefix would make Ctrl+- a split. |
| Prefix, then Alt+Shift+= / Alt+Shift+- / Alt+Shift+0 | Set gerdr's own text 1 px bigger, 1 px smaller, or back to 17 px (also the launcher's "Bigger text" / "Smaller text" / "Reset text size" rows; the help shows them as Alt++ / _ / ) on a US layout). Every text in the chrome steps with it, and its rows grow to fit; the sidebar grows too, keeping the width it was dragged to in characters (saved at 17 px); the panes' apps keep their size, unlike the zoom. From 12 to 24 px. Kept as `[ui] text_size` in the settings file; a toast says the size. |
| Prefix, then O | Open the machines panel, or close it again (also the launcher's "Machines" row, and a machine's chip in the footer or its "Open" button among the background tasks, which open it on that machine). The machines gerdr reaches are listed on the left, with a last row adding one (it opens the connect dialog); the selected one on the right: its address, how its link stands, herdr's version, its load, and what of this gerdr's features runs there, each with Show, Stop and Open feature buttons. Up / Down move through the machines, Tab and Shift+Tab through the buttons of the one selected, Enter presses the focused button (on the list: the machine's main one, Connect or Disconnect), Del arms the machine and a second Del removes it (asking at once when sandboxes this gerdr answers for stay on it), Ctrl+E (or its Edit button) edits its name and address in a form in place of its detail (F2: on the name), Esc closes. In the form Tab goes between its fields and buttons, Enter or Ctrl+Enter saves, Esc leaves it (a second Esc closes the panel). Saving a new address tries it first, as the connect dialog does, and keeps it only once that machine answers, and only if it is the same machine (its gerdr machine id): Esc or Stop stops trying, and Save anyway keeps it untried (not once it reached another machine). A new name moves what gerdr keeps under the old one (the settings, the projects' `machines` and `machine_folders`) and keeps the link up; its toast's Undo gives the old name back. A machine can have several addresses (the office's and home's), tried in their order, the one that answered last first; a lost link tries them all again. In the form each address is a field, with a × taking it out and "+ Add address" under them (Ctrl+N adds one, Ctrl+Shift+Up / Ctrl+Shift+Down move the focused one up or down the list, Del in an empty one takes it out); an address that answers as another gerdr machine id than the machine's is passed over, and said so if none other answers. Two saved machines that are one (the same gerdr machine id, as any of them answered at some time) say so on each other's detail, with a "Merge" button: the selected one keeps its name and gets the other's addresses after its own, and the other goes, what was kept under its name (the projects' `machines` and `machine_folders`) moving to the one kept; it asks first, as it can't be undone. Ctrl+PgUp / Ctrl+PgDn (or the tabs in its title row) go between Machines and Placement: where each of the open project's stages runs when a feature doesn't choose its own (its agent, Verify's checks, Manual test's sandbox), kept in the project's file under `machines`. Up / Down go between the stages, Right, Enter or the stage's button give it the next machine (this one, each saved machine, least busy), Left the one before; each row says how many features choose their own. A press that changes a feature another machine writes takes it over first, as on its page. |
| Prefix, then [ | Open the select and copy viewer on the focused pane's output. The caret moves as in vim (h j k l, w b e, 0 ^ $, g / G, Ctrl+U / Ctrl+D, Space a page). V / Shift+V select from the caret by characters / by lines, Ctrl+A selects all. Y, Ctrl+C or Ctrl+Shift+C copy the selection; Enter copies it and closes. `/` or Ctrl+F finds: in its field Enter / Shift+Enter go to the next place found or the one before, from the text N / Shift+N do, and F3 / Shift+F3 from either. Tab goes between the search and the text. Ctrl+R reads the output again. Esc clears the selection or the search, then closes; Q closes. |
| Ctrl+Shift+U | Set a feature's worktrees up (feature tab, Build and Verify): copy the ignored files and environments they lack from main, then run the project's setup commands. Nothing there is overwritten. |
| Ctrl+Shift+I | Show a feature's setup log (feature tab, Build and Verify, once a setup started; also the "Setup log" button, the setup's row in the tasks panel and a failure's toast): its last run in the select and copy viewer, followed live while it runs. Selecting holds the following until the selection goes. On the Manual test page, once a Prepare step failed the sandbox here: what that step printed in its last run, in the same viewer (also the "Show log" button and the failure's toast). |
| Shift+Enter | In a field of several lines: a new line, Enter being the panel's action (a diff's review comment, a feature's own checks, a Manual test criterion's note and the comment on an AI review finding, on their cards, and the note on the criteria strip). A note on a card or the strip wraps to its width and grows with its rows up to five; past them it scrolls with the caret, a scrollbar at its right edge showing how much is above and below, and Up / Down go a row as wrapped. |
| Alt+Enter | In a launcher: open the selected row in a new tab (Run opens it in a split otherwise). In an agent chat's reply box: send the reply the other way, plain where Send compacts first, else compact and send (see Alt+Shift+C). |
| Space | In the home setup form: tick the row, or untick it. |
| Del / Ctrl+Shift+Del | In the home setup form: take the repository out of the list / copy none of the files on offer, or stop a failed setup where it is (its Skip and Stop here buttons). |
| Enter / Ctrl+Enter | In the home setup form: go on (Next, Start, Continue, Copy, Open project). In a file's text on its review, Enter only goes to the next row and Shift+Enter breaks the line; Ctrl+Enter starts from there too. |
| Space | On a check's card on Verify's page: skip the check it borrows, or stop skipping it (also its Skip / Don't skip button). It saves at once, with an Undo, and applies from the next run. |
| Alt+T | On the feature tab's Verify: edit the checks only this feature runs, a line each (also the `⋯` menu's "This feature's checks…"). Enter saves, Esc keeps a draft. |
| Alt+B | In the new feature dialog: choose the branch the selected repository's worktree starts from (the first ticked one from the title; also its "from <branch>" button). It lists the repository's branches, the default first; typing filters them, Enter uses the selected one, Esc clears the filter and then goes back. The default is the branch the project's settings give it (`workflow.base`), else what origin says now, else the local `origin/HEAD`, else the checked out branch. A repository added to a feature later starts from that default too. In the review dialog ("Review pull requests…" in the sidebar's header and Features menus, or Review on a pull request), it lists the selected repository's open pull requests instead, yours first; Enter picks one, and each repository nobody chose for gets its one open pull request on the same branch. Space on a repository leaves it out, or lists its pull requests when none is picked. Repositories with none picked are left out of the review. |
| Alt+W | On the feature tab of someone else's pull request's review: fix it here (Fix here…, on its pull request's card), asking once gerdr read that the user can push to its branch (refused for a fork whose author doesn't let maintainers push): its findings, comments and failures then go to an agent as for one's own (a done AI review opens again while findings marked to fix wait), it is set up, and Ship sends the fixes to its branch, as ticked there, a review optional. Again, comment on it instead, while nothing fixed here is unpushed. |
| Alt+N | On the feature tab of a pull request review: open the review dialog on the pull requests it holds (Pull requests…, on the first pull request's card). Picking one in another repository adds it, its worktree made next to the others (set up only when it is yours); leaving one out takes its repository out of the review, asking first when that loses work. A repository can't swap one pull request for another in one go: leave it out first. Repositories the review doesn't hold are never picked for their branch here. A title typed there renames the review, and its workspace when that still had the old name. A review still titled after its pull requests ("#12 Fix login +1") is retitled as they change. Save applies it. |
| Alt+X | In the dialog connecting a machine, and in the machines panel's form editing one: press the button fixing what failed (Copy command, Open terminal). Only there. |
| Ctrl+Shift+T | Start a feature's sandbox on the feature tab's page of the stage it is at, from Build to Manual test, after a dialog asks which commands run in it (Space checks; the feature keeps the choice, and Ctrl+Shift+G and Ctrl+Shift+X go by it without asking); stop it, asking, once it runs (at once while it starts). With the sandbox on another machine it shows the sandbox's terminals instead, and Ctrl+Shift+Q stops it. |
| Alt+Shift+T | On the feature tab's page with the sandbox (Build to Manual test), once a Prepare step failed the sandbox: have an agent of the feature's own fix it (also its "Fix with agent" button, the page's primary then, Enter included). It is the fix agent picked on the page, told the step, what it printed and where its log is; it opens in a tab of the feature's workspace, its card on the page, and its commit goes through no fix round. Start sandbox is the user's to press again. The Sandbox card names the line that says why (an error, not the hint after it) and the few lines around it. |
| Alt+Shift+K | Open a shell inside the running sandbox, in a new tab "Sandbox shell N" in front, in the feature's folder (feature tab, Build to Manual test; also its "Shell in sandbox" button). Each press opens one more; they close as the sandbox stops. With the sandbox on another machine, the tab opens in that machine's herdr and shows here. The shell is the feature's `sandbox-run` script, which also runs single commands (`sandbox-run <command>`) and reaches its containers (`sandbox-run compose exec …`). |
| Ctrl+Shift+Y | Open the running sandbox's app, in a tab inside it (feature tab, Build to Manual test). With the sandbox on another machine, in a tab here, through ports opened on this machine. The app's first page: the project's `workflow.sandbox_pages` list them (set on the Pages tab of the project commands dialog, which suggests what the Run commands tell of and says what listens in the running sandbox; a running sandbox opens them at once; the sandbox page's Edit pages… and the "Nothing listens" toast open that tab), else its commands do, read through a shell script they run (a JavaScript dev server such as Vite or Nx first, its port guessed from what listens; a Django server: its site, then its admin; Expo with a web client last), else what listens. |
| Alt+Y | From Build to Manual test, with the sandbox's app having more than one page: open the one after the last opened (also a button for each, after Open app). |
| Ctrl+Shift+N | Open the running sandbox to the network, for a phone, asking first; or close it at once (feature tab, Build to Manual test; also its "Open to network…" / "Close to network" button). Only a sandbox on this machine. |
| Prefix, then Shift+C | Give the keys to the criteria strip over a feature's sandbox app (a web pane of its workspace at the sandbox's page, while it is at Manual test), unfolding it; again, or Esc, or a press on the app gives them back. With the keys, a row of key hints under the strip says what they do (a click on one presses it), and F1 lists them all on the feature tab's keys page, under Manual test's criteria: Space / Enter pass the criterion shown and go to the next not passed (not tried or failed), F fails it and opens its note (Edit note… on a failed one, Still wrong… on one whose fix was made: saved, it goes with the next fixes), Del takes its result back, Up / Down (or Ctrl+PgUp / Ctrl+PgDn) go to the previous / next criterion or issue not passed (P, or the check button beside the arrows, steps through passed ones too, kept in `state.json`), Ctrl+O shows it on Manual test's page, Alt+Down folds the strip to its chip (kept in `state.json`), Alt+C adds a screenshot of the page to its note, or to the issue shown while it is open (its Screenshot button too). Writing the note, Enter saves it; Esc leaves the criterion as it was, what is written kept as a draft for its next note (Ctrl+Shift+Del discards it), Shift+Enter breaks the line and Alt+C adds a screenshot. C adds an issue: the strip then shows it, and the issue dialog's "Add a screenshot of the page" checkbox (Alt+C there, kept as last left) takes one with it once saved. S selects an area of the app to add an issue on (its Select on page button too): drag a box or click an element, Esc in the page stops; the issue dialog opens with it, and its screenshot is of the area. While it waits, the button reads Cancel selecting, and S stops it too. The strip and the criterion's card on the page show one result and one note. |
| Ctrl+Shift+G | Start the sandbox again on the same data (feature tab, Build to Manual test). |
| Ctrl+Shift+X | Reset the sandbox's data from main's, or remove a stopped sandbox with its data, asking first (feature tab, Build to Manual test). |
| Ctrl+Shift+A | Pick the next agent on the feature tab's selected stage (the chips on its agent card), a toast naming it. It applies from the agent's next start; one running goes on. On a page sending fixes (AI review, Verify, Code review, Manual test) it picks the agent fixes go to when the stage has no agent to start, or on AI review while its findings have the keyboard. |
| Ctrl+Shift+E | Take over a feature another machine writes, on the feature tab (also the "Take over" button): it is written here from then on. Any press that changes such a feature does this first. On a feature taken over here, hand it back to the machine it came from (also the "Hand back" button): the gerdr open there takes it, its sandbox there included. |
| Ctrl+Shift+Q | Stop the selected stage's agent on another machine, on the feature tab (also the "Stop agent" button on its agent card), asking while it works; on Manual test, the sandbox on another machine, asking. Closing its Show agent tab only ends the view. On a Starting page, stop making the feature, asking (Discard once a step failed). |
| Ctrl+Shift+W | Pick the machine the selected stage's next agent, Verify's next run or the next sandbox goes on, on the feature tab: this one, then each connected machine, then whichever is least busy (the "Runs here" or "Runs on" button on its agent card, or on Verify's and Manual test's page). It applies from the next start; what runs stays where it is. The project's file can give each stage a machine under `machines`, or `least busy`. Not offered with no machine saved, while Verify's checks run, or while a sandbox has a record: its data is on its machine, so it is removed first. |
| Alt+Shift+E | Pick the effort of the selected stage's agent on the feature tab (the "Effort:" button right of "Model:" on its agent card; the fixes' agent where Ctrl+Shift+A picks it), for an agent whose model is picked there: the levels that model has (Claude Code: low, medium, high, xhigh or max; Grok: as its model cache lists them). It starts the agent with `--effort <level>`, for that session only (the agent's own default stays), and a chat gone back to is told it again; it applies from the agent's next start, one already open keeping its own. A new feature starts each stage with no pick on gerdr's effort (`[effort]` in Settings; by default high for Plan review and AI review, else medium, a fix round's Build too; the button shows it), fitted to the nearest level the agent has (Codex is started with `-c model_reasoning_effort`, pi with `--thinking`, Antigravity CLI with `--effort`; OpenCode's `/variants` is picked before its prompt goes); Default leaves it to the agent. Features made before keep Claude's own. On the phone, the stage card's Effort button asks for the level. In an agent's chat: pick the effort its agent reasons with (also the effort's button right of the model's; on the phone, the button there). It is gerdr's list for every agent, of the levels its model has. Claude Code, Grok and Antigravity CLI take the level picked as their typed `/effort <level>`; for Codex, OpenCode and pi gerdr opens their own effort menu and moves its arrow onto the level nearest the one picked ("Switching the agent's effort to …" while it does; a toast says why it couldn't). Cursor has none: its models' names carry the effort. |
| Alt+Shift+B | In an agent's chat, from the list or the reply box: list the side questions (`/btw …`) asked in the agent's session, the latest first, in the waiting panel's place as the model's list (also Side questions in the reply box's row on a narrow pane, or the list right of the chat on a wide one). Down / Up move, letters search, Enter or a click shows that one's card in the chat, Esc closes. |
| Alt+Shift+Y | In an agent's chat whose agent can run every tool without asking (Grok's `/always-approve`), from the list or the reply box: turn that on, or off (also Auto-approve in the reply box's row, right of the effort). gerdr types `/always-approve on` or `off` as a reply is, and never sets it anywhere else: how a session starts is the agent's own setting. The button says what the agent says it is, read from it after every turn: "Auto-approve on" in the warning's tone, "off", or "?" when it couldn't be read (the pane says why). A toast says what was asked. Refused while the agent works, waits on an answer, or is paused; an ask already waiting stays and is answered as before. The phone's agent page has the same button under its reply box. |
| Alt+Shift+C | In an agent's chat, from the list or the reply box: have the agent compact its context, keeping a summary (also Compact in the reply box's row, left of Send, with how full the context is left of it while it fits). gerdr types the agent's own command, as a reply is: `/compact` (Claude Code, Codex, OpenCode, pi, Antigravity CLI), Cursor's `/summarize`. Refused while the agent works, waits on an answer, or is paused. The phone's agent page has Compact in the row under its reply box too. Once the context is known and at `[chat] compact_above` tokens or past it (150000 by default, 0 never), Send is "Compact and send" and the context's words say "context 180k / 1M, over 150k" in the warning's tone: gerdr has the agent compact, holds the reply, and sends it once the agent has worked through the compact and is idle again (a reply that starts with `/` is a command, and Send stays Send). The ▾ right of Send lists both ways, the one Send does marked; Alt+Enter in the reply box sends the other way. While a reply is held, Send says "Take back", the context's place "sends after compacting", Esc in the reply box takes it back (as does Take back), and Enter sends nothing. A compact that fails or doesn't start within 30 s, an agent that waits on an answer or is gone, give the reply back into the box, ahead of anything written since, with an error toast; with nowhere to go, the toast holds its words. One reply is held per pane. The phone has the same: its Send compacts first past the limit, a ▾ chip under the reply box offers both ways, and while a reply is held it shows "Sends after compacting" with Cancel. A reply is taken back to the side that wrote it, whichever side cancels. |
| Alt+Shift+A | Pick the model of the selected stage's agent on the feature tab (the "Model:" button on its agent card; the fixes' agent where Ctrl+Shift+A picks it), for Claude Code and Cursor. It applies from the agent's next start; one already open keeps its own. Default leaves it to the CLI. Cursor also keeps a picked model as its default for all its chats, as its own `/model` does, and its picker says so. In an agent's chat (Claude Code and Cursor): pick the model its agent runs on now, in gerdr's list shown where the other agents' own menus show (also the model's button right of its modes; on the phone, the model button there). gerdr types the agent's own `/model <id>`, which both keep as their default for new chats; a paused agent, or one waiting on an answer, is refused. Codex, OpenCode, pi and Antigravity CLI: open the agent's own model menu in the chat (see the agent chat row). |
| Ctrl+Shift+B | On the feature tab's Build page: go between one agent through all milestones and a fresh agent per milestone (also the "Agents" choice on the page), which a new feature starts on. It applies from the next milestone; an agent at work goes on. On a page sending fixes (AI review, Verify, Code review, Manual test, also from Code review's code), under the card of the agent fixes go to: go between "Agent per group", the default, where a fresh Build agent makes each fix group (asked first when the one there is small enough to keep), and "One agent", where the Build agent open makes them all with its chat (also the "Fixes" choice on the page). One agent starts a fresh one too while its tab is closed, it is at work on a plan asked, or another agent or model is picked. |
| Ctrl+Shift+K | Skip Plan review on the feature tab, asking only when something would be lost. Its toast's Undo reopens Plan review, as Reopen does. |
| Ctrl+Shift+D | On the feature tab: from a final plan back to the decisions. |
| Ctrl+Shift+L | In the new feature dialog, the project picker (again: back to the repositories; also its "Link project…" button). On the feature tab, show or hide all repositories: the strip unfolds into rows of what the feature holds, its context, those removed and those not added, each with the buttons of what it can become (also the strip's end button). |
| Ctrl+Q | Stop a project's session (project menu). |
| Ctrl+Alt+U / Alt+Shift+U | In the project menu: write the selected project's shared file, `.gerdr/project.toml` in its home folder, or open it in Zed once there is one (also the current project's row's arrow button) / list what of the project shown differs from it, each to take from it or port to it, and the file to open (also the Review button of the toast saying both changed). See ADR 0008. |
| Ctrl+Alt+H / Ctrl+Alt+R | In the project menu: set up the selected project's home repository (also the project shown's row's branch button; in the new project form, for the new project: its Set up home… button), or add to it when it has one / add a repository to the home of the project shown (its row's button then). See ADR 0022. |
| Ctrl+Alt+D | In the home setup form, once the setup is done: have an agent draft the home's `AGENTS.md` and shared project file (also its Draft with agent… button, which picks the agent first). |
| Alt+1 / Alt+2 | The repos panel's Diff and Log tabs (Alt+3 Stashes). On the feature tab's Code review page: show the code, or the fixes its comments asked for (also the switch under the rail). Text being written in the diff takes them as any key. |
| Alt+I | On a criterion or issue of a feature's Manual test page: show its first screenshot in the screenshot viewer, full screen (also a press on one of its screenshots, which sit small side by side under its note while its row is open; one whose file is gone says "file gone"; the × in a screenshot's corner asks to delete it). In the viewer Left / Right (`h` / `l`, or its Previous and Next buttons) go through the row's screenshots, round the ends; Del (its Delete button) asks to delete the one showing, from its failure and from disk; Esc, Alt+I, Close or a press off its buttons close it. |
| Alt+E | On the feature tab's AI review page: show the history, the findings of every earlier review and the fix rounds over, or fold it (also each card's Show and Hide buttons; the footer names it "history"); on its Build, Verify, Code review and Manual test pages, the fix rounds in the history the same way, and on Discover's and Plan's, the draft cards. Once the next review is read, the one before folds to a card with its name and how it went. Its findings are a record, as they stood then. Findings stay on the page once being fixed, while the code changes and while the next review runs: until that one is read they can only be looked at, and `f`, Ctrl+E and Del say why. |
| Ctrl+H / Ctrl+Shift+H | Snooze / snooze until tomorrow; Alt+H shows the hidden items (inbox). |
| Ctrl+F or / | Search within what has focus. In the repos panel's tree (or its commit field), Ctrl+F filters the tree instead: a field on the Changes toolbar (also its filter button) shows only the repositories whose name, feature or branch says what is typed, their headings open, and says how many; actions and Ctrl+A act only on those shown. Enter, Tab or Down give the keys to the tree; Esc clears it, then closes it (from the tree, Esc closes it before the panel). There `/` still starts the commit message. On a feature's stage page, `/` or Ctrl+F (also the search button at the right end of the page's bar) opens page search: a bar over the page's column finds what is typed as it is typed in every line of text the page shows (files, cards, checks and their output, criteria, headings, and the activity when it is at the page's end), tints the places and hides nothing; its count says "3 of 17", ticks on the page's scrollbar say where they are, and the first one found shows. Enter or `n` goes to the next, Shift+Enter or Shift+N to the one before (also the ↑ / ↓ buttons), round the ends: the page scrolls to it, the card holding it is selected and, folded, opens while it is the one gone to; matches in folded cards count. Tab or Down give the keys back to the page, the search open; Esc clears it, then closes it. Another stage's page closes it. A note or comment opened while it is open takes every key from it, Esc and Enter too: the search stays open without them until the note is put away. The page never scrolls by itself as it changes. On Code review's page the diff has its own search while it has the keys. A file's tab in Preview searches its page the same way, with the same keys, in the bar at the right of its title row where Review's search goes: what is drawn, headings and table cells included, and the comments on its cards; the page scrolls to the one gone to. In Split the page pane, with the keys, has that search and the review its own. `*` and `#` act on the source, so do nothing on the page. `*` / `#` search the page for the text selected with the pointer, else for the word under the pointer as a word of its own (the field says "Whole word"), and go to the place after it or before it; typing ends the whole word. A query with a capital letter finds only that case. In a diff, Ctrl+Shift+F opens its search from anywhere in the panel, and `n` / Shift+N or F3 / Shift+F3 go to the next place found or the one before. |
| Alt+Shift+F | The repos panel: fetch the checked repositories, else all (Ctrl+F there filters the tree). |
| Alt+A, Ctrl+P / Ctrl+Shift+P, Ctrl+L, Ctrl+G, Alt+D, Alt+S / Alt+Shift+S, Alt+Del, Shift+S | The repos panel's own: amend the last commit with the checked files (a message typed replaces its own); push the checked repositories, else the selected / force push them, with lease, asking first; pull the checked, else the selected; continue a merge or rebase stopped on conflicts; mark the conflicted file resolved (on a repository, all); stash the selected repository's changes / pop its newest stash; delete a local branch picked in a menu, asking first; stop the batches running, their git commands killed (Shift+S stops all, as on Verify's page; not while writing the commit message). Space checks the line, Ctrl+A everything or nothing. |
| Alt+Up / Alt+Down | In a diff: the file before or after. |
| u / U, Shift+R | In a diff that can edit (repos panel, worktree; not a feature's code review): undo the last edit to the file / do it again (not Ctrl+R); restore the change at the caret or the lines selected. Vim's deletes, yanks and pastes work there too; F1 lists them. |
| Del | Delete the selected row: the first press arms it (row shows "Press Del again"), the second deletes; an Undo toast follows when it can be undone. On a repository of a feature with several, Del takes it out of the feature: one on the feature's branch asks at once (no arming, see "Destructive actions"), and is refused with commits; one kept only as context arms, and offers Undo. Del never abandons a feature: elsewhere on the feature tab it does nothing, and Alt+Shift+Del abandons it (or removes a done one's worktrees), asking first (also the Abandon button). On an AI review finding, on its stage's page (its card) or in a feature's code review, Del dismisses it and asks why first (no arming), or reopens a dismissed one (Reopen); `f` marks it to fix, and on one to fix takes that back (Reopen). On the page a decision on an undecided card (`f`, a confirmed dismissal, its buttons) moves the card down among the decided (dismissed ones last) and the keyboard to the next card left to decide; the toast offers Undo while others are left. Decided ones close to a line until selected. A dismissed one has a grey stripe down its left edge and its reason first on that line, after "dismissed:"; opened, the reason is in a "Why dismissed" box under its title. An item the user added themselves, or a comment left in the diff shown as a card, is a row delete: the first Del arms it, the second deletes, and an Undo toast follows (not once it went to Build). Its Delete button goes at once, with the same Undo; in the diff an item of the user's own also goes on the first Del. On a criterion's card on a feature's Manual test page, Del clears its result at once (no arming: Space or `f` gives it again). Plan review's suggestions go the same way, on their cards and as flags in the plan (its Review in plan tab): Del rejects one and asks why first (no arming), or reopens a rejected one (Reopen); `f` accepts it, or takes that back (Reopen; a question not answered opens its answer field on the page, and is accepted once answered; in the plan it says to answer first). A rejected one folds to its first line, on the page and in the plan, as a dismissed finding does (on the page its grey stripe and "Why rejected" box too). One of the user's own is a row delete, armed first on the page, with an Undo toast. In the inbox, Shift+Del deletes a todo at once, with an Undo toast; in the worktrees panel, it deletes the merged worktrees, pressed twice. In the repos panel Del asks first instead of arming: in the tree it discards a file's or folder's changes, in the Stashes tab it drops the stash picked, in the branch menu it deletes the branch picked. On a feature of the AI work stats' Features tab, Shift+Del (or the row's trash button), not Del, deletes the feature's kept AI work on this machine; it can't be undone, so it asks at once (no arming). |
| Backspace | Deletes text as ever. In an agent's chat, with the caret at the reply's start and files attached to it, it takes the last file off (also a press on its chip). |
| Ctrl+Shift+Del | Abandon what is in progress, asking first: abort a merge or rebase (repos), start the feature tab's current stage over (not Discover: Ctrl+R starts its agent afresh), drop the fix plan open on its page, before its fixes went or once its agent stopped with fixes left (what it was to fix comes back, and its agent isn't stopped). Starting over closes its agent, moves what it made to the feature's archive and frees the stage before it. On the Ship page, while an agent merges a base in: stop it and abort the merge. While a note or comment is being written: discard it, and its draft. |
| Ctrl+Del | Dismiss every listed row of the selected row's group (inbox Services; also its label's "Dismiss all" button). One Undo toast brings them all back. In a diff (repos panel, a feature's, a file under review): delete the review's comments, asking on a sheet (Clear review). Not while a comment is being written: there it deletes a word. |
| Ctrl+I | Ignore the selected service error, or stop ignoring it (inbox). An ignored error goes under "Ignored errors", folded to its count; Alt+I (or the label's Show button, or a click on the label) lists them, dim. It sends no notifications or counts. Del there forgets it (armed first). Undo toast. |
| Ctrl+T | In the inbox: add a ticket repository to the open project, typed as `owner/repo` (or `host/owner/repo`); Enter adds it, and the inbox reads its issues. |
| r / s, Alt+R / Shift+S | The feature tab's Verify page: on a check's card (Tab goes to the cards, Enter shows its terminal), run it again, or stop it; anywhere on the page, run the failed ones again, or stop them all. While the checks go, Enter only says they run: it never stops them. Once they failed, Enter plans the fixes (Plan fixes is the page's primary, so the plan shows what is to be fixed first, also when every failed check passed the run before); Ctrl+Enter makes them with no plan. Enter runs the failed ones again when the machine failed them all (a full disk, too many open files: the page and a toast say so, and Alt+R runs them however many failed). A check failing for its code while others still run starts its fix plan at once; what fails later goes back into that plan, and its fixes wait for the checks to end. Ctrl+Shift+U and Ctrl+Enter refuse there, as a setup or fixes would change the code under them, and their buttons are hidden. |
| ] / [ | Any diff (repos panel, worktree, code review, a file under review): go to the next or previous AI review finding or comment, in the diff's order (in the plan's Review in plan tab, the next or previous suggestion), past the last back to the first. A folded file unfolds, and a long one shows whole, to show it. The diff's title row has the same as buttons, and its scrollbar a tick per comment while no search is open. |
| Shift+A | A feature's code review at Code review, once fixes changed files viewed before: all its changes, or back to only what changed since the last review (also its All changes / Since last review button, beside Add comment…). It opens on the latter: a file viewed and committed again since shows only its diff from the blob viewed, saying so under it; one viewed and unchanged opens folded; one never viewed shows whole. A file with a comment of the user's on lines that diff hasn't shows whole, so the comment isn't taken for outdated. |
| Shift+O | In a feature's code review, on a comment whose fix is made ("fix made in 1a2b3c4"): show that commit's diff, read-only, over the review (also its Show fix button); Esc closes it. |
| Space | On the feature tab's Ship page, once Tab has gone to its rows: tick a step or what comes after it, or move a repository's choice to its next way (Pull request, Merge only, Nothing; also a click). It saves at once. Enter still presses Ship…, or Finish… with no step ticked, which asks first as nothing gets pushed or merged. |
| Space / Alt+Shift+Down | A feature's code review: mark the file viewed, or not (as Space checks a file in the repos panel), on the diff or on its line in the file list, the same tick; on a folder's or a repository's line, the files under it that can be, a toast saying how many were left out as not committed; go to the next file not viewed (Alt+Shift+Up: the one before), from the diff or the file list, as the ↑ and ↓ buttons over the file list do. A criterion's row on a feature's Manual test page: mark it passed, or not, Enter too (passed, it folds to its line); `f` marks it failed, with a note saying what went wrong, written on the card (Enter saves it; Esc leaves the criterion as it was, what is written kept as a draft for its next note), or edits the note of a failed one. On the card, Pass and Fail stay in place: the one chosen is filled, and pressing it again takes it back. |
| Alt+F / Alt+Left / Alt+Right | The repos panel's file tree and a feature's code review's file list: list the files flat or by folder (kept in `state.json`, one for both) / fold everything / unfold everything (also the buttons on the list's toolbar). On a feature's Manual test page, Alt+Left / Alt+Right fold every criterion / open every one (the Fold row's All and Open all). |
| Alt+P / Alt+Shift+P, Alt+O / Alt+Shift+O | On a feature's Manual test page: fold / open the criteria passed, and those read: opened or marked. Also the Fold row over them (All, Passed, Read, Open all). A feature's criteria start folded; what is open and read is kept in `state.json`, per feature, and a criterion folds when it passes. |
| F1 | Every key of the focused panel, when its footer can't show them all. |
| Ctrl+C | Copy. Never closes anything. On the feature tab's page, text dragged over with the pointer (a double click takes a word, a triple a line) is selected, and Ctrl+C or `y` copies it, lines side by side or wrapped joined by a space; Esc lets it go. A link in a stage's file there, or in an agent's words in its chat, shows in the accent colour, and a click on it (not a drag from it) opens a web page in the workspace (the feature's, from its page), or a file (a path, relative to the file's folder or the agent's) in the workspace's Zed at its line (`#L12` or `:12`), else in a Zed of its own; never with `xdg-open`, as the link is an agent's. A link to a file that isn't there says so. A code block in a file there, or in an agent's chat, names its language on its head and has a Copy button at the head's right: a press copies its lines (a tool's output in the chat has no head). On the page its lines are dragged over as its text is. With nothing selected, Ctrl+C there copies the feature's path. In any diff (repos panel, worktree, a commit, code review, a file under review, evidence) it copies what the cursor is on, as `y` yanks it: the selection, else the line (a removed one too), a file's path, a hunk's lines, a comment or finding's text. A read-only diff refuses edits and pastes, never yanks. The cursor's row has the same as a Copy button. |
| Ctrl+Shift+C / Ctrl+Alt+C | Copy, as Ctrl+C does, for hands used to a terminal: the selection in the select and copy viewer, a worktree's path, an inbox row's link, the feature's path. / Any diff (repos panel, worktree, code review, a file under review), from anywhere in its panel: copy the user's review comments, as Markdown for an AI agent; refused with none. |

A chord means one thing across all panels. A verb with direction says it in
the label ("Merge main into branch", "Squash into main").

A key is written in one place, not on the button that does the same thing:

- A button shows its label only, with no key on it or in its text.
- The footer shows the panel's keys, as keycaps. A click on a hint presses its
  key, so a footer hint isn't a button in this sense.
- A tooltip shows a button's key on hover.
- F1 lists every key, including those the footer can't fit, in a column of
  keys beside what each does. Its footer hint reads "keys" on every panel.
- A menu row may show its key at its right end, since a menu has no footer.
- A panel's keys are one table (`key_table::Binding`): the handler, the
  footer, a click on a hint and F1 read the same rows, so a key can't be
  hinted without doing what the hint says, or work without an F1 row. A row
  matches the key's own symbol and its modifiers, as `keys::hint_key` reads
  the chord, never what Shift typed.

The footer says what the buttons say:

- A key doing what a button on the page does is hinted with that button's
  label, first letter lowered ("Go to Plan" is "go to Plan", "Restart" is
  "restart"), taken from the button where the hints are made (the feature
  tab's `said`, the inbox's detail buttons, Ship's keys), so the two can't
  drift. A feature page's key with no button on the page says its
  outcome's hint words (`PanelOutcome::facts`, `features/outcome_facts.rs`).
- One key per footer, one meaning per key on the feature tab: `Enter` presses
  the page's primary button, `Ctrl+Enter` passes the gate (approve, mark
  passed, make fixes), `Ctrl+Shift+Enter` sends back (plan fixes, reopen, ask
  the reviewer), `Esc` never saves, `Del` is only the focused card's or row's.
  A gate's key isn't hinted twice: where Enter does the same as `Ctrl+Enter`,
  the footer shows `Ctrl+Enter`.
- The feature tab's footer keeps to the page and what has the keys: the
  header's `⋯` menu rows (Open tab, Copy path, Stats, New feature…, Abandon)
  show their keys at their right, the other features' and the repository
  strip's buttons in their tooltips, and all of them in F1.
- Every footer centres its rows, in the text colour.

Where a key or a press goes is the UI model's choice, not the shell's
(ADR 0009). `ui::keys::route` decides from plain facts whether a popup,
the prefix or the app gets a key, and returns `Effect`s; the shell runs
them once the keyboard's filter is done. `ui::pointer` does the same for
a press, a release and the wheel. The popup that gets a key decides on its
own struct and returns its module's `Outcome`, which the shell applies.

## Popups and panels

Every popup stacks in one order (`Overlay::ORDER`): the tooltip, the
dialogs, a name being typed, the menu, the toasts, the welcome screen, the
help, the panels, then the criteria strip, a file's tab, the feature panel
and a chat. Input goes to what is on top, and paint keeps the same order.

- A dialog takes every key, the prefix too. A press outside one with a
  text field leaves it open, so nothing typed is lost; one without a field
  is cancelled.
- A panel opens and closes on its prefix key, and a press outside closes
  it. Over it the prefix acts on gerdr itself, the help and the panels
  that open over others, nothing else.
- A name being typed keeps the name on a press outside, and the press goes
  on to what is under it.
- Only the left button presses in a popup, unless its facts say every
  button does (the menu, the repositories panel).
- A menu row that can be taken away has a "×" at its right: a press there
  or Del on it takes it away, and the menu stays open, showing what is
  left. Shift+Del picks the row taking them all, which shows the key.
- Each popup is one module that declares these as its `Facts` (ADR 0005).
  A test checks every popup against the rules of its class.

## Text fields and the pointer

Every text field takes the pointer the same way, one line or many, in an
overlay, a dialog, a rename or a diff's comment:

- A click puts the caret by the nearest character, Shift+click reaches the
  selection there, a second click in a row selects the word, a third all of
  it.
- A press held and moved selects. It picks only text in view: moving past the
  field never jumps the selection on.
- A press held past the field's text scrolls it, moving or not, faster the
  further past (`scrollback::edge_speed`, `scrolling::edge_steps`). A diff's
  row range does the same past its rows.
- A field too small for its text scrolls only as far as its caret needs
  (`Line::scroll`): the text under the pointer stays put while the caret
  moves in view.

Text that is only read and can be selected (the feature tab's page, the
scrollback viewer) takes the pointer the same way: a press and drag select
by chars, a double click a word (or the gap between two) and a triple click
a line, and a drag on from either goes by whole words or lines, keeping the
first. Shift+click reaches the selection there by the same. Held past the
text's top or bottom it scrolls on, moving or not. Diffs differ: their
press and drag pick whole rows and a double click opens the line in Zed;
on a comment or an AI finding, a double click selects all its rows instead,
and Ctrl+C or `y` copies what it says.

What takes a press is what was drawn. Paint keeps each surface's layout in
`chrome::Drawn`, and hits, hover, controls, fields and scrollbars read it
from there; input never lays a surface out again (ADR 0007). The pointer
is a hand over every control that takes a press and nowhere else
(`Popup::control_at`), and an I-beam over text it can select. With
`GERDR_DEBUG_HITS=1` gerdr outlines in red every spot that takes a press.

## Destructive actions

- Ask before anything that stops a running process, deletes unmerged work or
  can't be undone. Don't ask when nothing is lost (idle chat, empty shell).
- Dialog buttons: Cancel on the left, the action on the right. Destructive
  actions (`confirm::Then::loses`: something is lost for good) are painted
  in the error colour; an action that goes on in the flow (Ship, Approve,
  Finish, Change decisions) is the primary button, so red keeps meaning
  "lost". Neither is the default: Enter on a dialog means Cancel until the
  user moves to its action. A confirm offering two ways on (`ask_or`: a fix
  round's "Keep this agent" or "Fresh agent") puts the other way between
  them as a plain button; the phone's sheet shows it too.
- A dialog asking for text is a form, not a confirm: Enter sends it,
  Shift+Enter breaks the line, Esc keeps what was typed as a draft for the
  next opening. That covers a finding's fix or dismissal, and a squash's
  commit message: the Ship sheet of a feature that squashes asks for it
  under its steps, so Enter there ships. Git never opens an editor: the
  message goes to `git commit` from the field, off the event loop.
- A dialog offers "Don't ask again" only where the choice is remembered and
  can be found again in Settings.
- Cheap destructive actions don't ask; they show an Undo toast instead.
  Reopening a done stage asks only while the next stage's agent runs; its
  toast's Undo marks the stage done again. Closing a feature's idle workspace
  doesn't ask; its toast's Open brings it back. Abandoning a feature asks:
  its worktrees and branches go, but their commits and uncommitted changes
  are kept, and its toast's Restore, or its row in Find and switch, brings it
  back open. Abandon is an outlined danger button, never the page's loudest.
  Just before a feature's worktrees go (abandoned, or removed once it
  ended), the project's `workflow.cleanup` commands run in each, as setup's
  do, for what they left outside them (test databases, say). Their output
  goes to `cleanup.log` in the feature's data folder; one that fails says
  so in a warning toast and the feature's activity, and the worktrees go
  all the same. Restore doesn't bring back what they removed.
- One exception, asked for: a repository on a feature's branch never leaves the
  feature without asking, even with nothing to lose. It takes a worktree and a
  branch with it, and agents may be working there.

## Feedback

- Toast levels: Success / Info for what happened, Warning for what needs a
  look, Error for what failed. Never report a failure with Info.
- The same toast text again replaces the one showing, not a stack of it; a
  toast whose button was done another way (the page's) goes. A toast names
  its cause, not gerdr's files. Toasts stack above the feature tab's footer.
- A dialog's keys at the left of its buttons start with Enter and the button
  it presses (Cancel first on a destructive one).
- Errors and warnings stay longer than info and pause while hovered; every
  toast can be dismissed. Toasts are painted above every popup but the
  dialogs, a name being typed and the menu.
- What the user must fix (config, missing tool, unreachable source) goes to
  `problems::report` as well, so it can be seen after the toast is gone. It
  also lands in the log file.
- Every edit to files on disk (diff view cuts, restores) says what it did.
- A stage's agent starts on its prompt in a tab behind the stage's page,
  clicked or not, and the page's Show agent goes to it. When Verify passes,
  the AI review page comes to the front of the feature's workspace; another
  workspace keeps the screen. Discover's agent is the exception: its first
  message is a question, so Start agent shows its tab, ready to answer in.
- Gerdr keeps the skills its agents work by in a folder of its own,
  `<data>/skills/<source>/`, a clone of `[skills]`' `source`
  (mattpocock/skills by default), and reads no other skills: not the
  agent CLIs' own folders, which the user never pointed it at. A prompt
  names each skill by its `SKILL.md` there, and the agent may read that
  folder. The page of the stage a feature is at says first, in the
  warning colour, which skills its stages still to run name (`[skills]`
  in Settings, a project's `skills`) that folder lacks, on the machine
  each runs on ("on desk: tdd"). A machine not connected, or one that
  couldn't be asked, is said ("Not checked on desk: it isn't
  connected"). Its Install skills types the clone (or pull) in a new
  terminal tab of the workspace, one per machine, another machine's over
  SSH in its login shell, so what runs shows (on the clipboard with no
  workspace); the card goes once a probe finds them. Another machine's
  agent is told the skills last found there: gerdr asks each machine a
  stage is placed on once after it starts. A retro or architecture
  review whose skills are missing asks to install them or start
  without. A missing skill is only left out of the prompt: nothing
  waits for it.
- A done feature's Ship page offers its retro (Retro): an agent of its own,
  on AI review's agent CLI, reads what gerdr kept of the feature (findings
  and why they were dismissed, review comments, fix rounds, Manual test,
  the evidence, `Blocked:` notes) and writes `retro.md`, shaped as a brief:
  each proposal in scope, with its acceptance criteria and the evidence
  behind it, a check before a line of guidance. Review retro opens it as a
  stage's file is reviewed: Send back pastes the comments into its retro
  agent while that still runs, else a new retro agent writes it again with
  them; Approve makes it a new feature, "Retro: <title>", of
  the repositories the feature touched, in its project and the projects it
  links, its brief the retro and Discover approved (ADR 0001). Retro again writes it afresh: it asks first,
  then closes the retro agent still there, and the last `retro.md` stays until
  the new one is written. While the retro agent works or asks, the Ship page
  offers neither Retro nor Review retro, and an open review greys Approve and
  Send back ("being written again"); comments wait as drafts. Its card, named
  "Retro · <agent>" as any own agent started for a task is named by it, says
  "writing the retro", "retro written · review it" (with Review retro),
  "asks you" or "stopped without a retro". Written, it is the user's turn:
  a toast with Review, a notification, and the sidebar's mark. Approved, its
  tab closes unless it still works. A retro made into a
  feature only reads. The project's `retro` is `offer` by default; `auto`
  starts it as the feature ships (its workspace opens again for it), unless
  its worktrees are removed then; `off` offers none. Its page is its
  workspace's tab, so removing the worktrees ends the retro: where retros
  are offered, the Ship page's Remove row and the Ship confirm say so.
- A later AI review reads only what changed since the last one, in the
  feature's own files, and leaves out the repositories that didn't change.
  When no finding waits to be checked and only the base came in (the
  feature's own change is the same patch, after a merge or a rebase, on a
  pull request too) or, not on a pull request, only test files changed, AI
  review passes on it with no agent, and the log and a toast say so; Reopen
  on its page has it reviewed.
- A stage agent's tab is named after its agent and stage ("claude · Plan"),
  and its sidebar row goes by its tab's name. Approving a stage closes the
  tabs of its files (its drafts' changes, Plan review's suggestions), and a
  fix plan's tab closes once its fixes go or its round ends: from then on
  they are only read, and the stage's page opens them again. One with a
  comment being written stays.
- Under a dialog or a panel (the AI work stats, a fix's commit), the feature
  tab's footer, and that of a review laid into its tab, offers no keys: what
  is over it has its own.
- An agent placed on another machine opens no tab here: nothing from another
  machine shows until asked. Show agent opens one tab attached over SSH, as
  does Discover's Start agent once its agent is up, if the user stayed on the
  feature's page. That tab takes the terminal from any other view, and closing
  it asks nothing, as it only ends the view. A view taken by another machine
  ends saying which ("Opened on desk"). The agent's card says "on
  <machine>". A machine out of
  reach reads "<machine> can't be reached", and its runs wait: only a list of
  that machine's panes can say a pane is gone. Meanwhile a run there offers
  only what needs no agent: the file at its gate, a block's reason, Continue
  (which says the machine can't be reached until it is back). An agent sent to
  start there reads "starting on <machine>" with nothing to press; unanswered
  in 2 minutes, a toast says so and Start agent sends it again. A late answer
  is still taken.
- A new agent waiting for its feature's code graph reads "starting · updating
  the code graph", also with nothing to press (ADR 0044). After 2 minutes it
  starts without it and a toast says so. An up-to-date graph takes too short to
  notice, so the wait itself has no toast.
- Work that waits for a feature's setup says so for as long as it waits (ADR
  0045): Build reads "setting up: … · the agent starts after it", Verify and
  the sandbox "waiting for the setup". Stop all and the sandbox's Stop end the
  wait, not the setup. Checks a failed setup holds read "not run: the setup
  failed", and Set up again is the page's main button.
- What a stage's button offers and what pressing it does come from one answer
  (`Next`, ADR 0004), so the press never does other than its button says. A
  blocked Build's button is "Read why": its build log, from its `Blocked:`
  line. Show agent stays beside it.
- Verify's checks and a setup placed on another machine follow the same rule:
  a check's Show opens its terminal in one tab, on request, and closing that
  tab ends only the view. A check told to stop while its machine is out of reach
  ends here after a moment and says it may still run there. A setup there sends
  small ignored files like `.env` to that account, privately, and its page
  says what it copied; environments stay here, and its commands build them.
- A connected machine's features of the open project show here too, with the
  machine's name first on their cards. The gerdr that made a feature writes it,
  and only one writes it at a time. Its page says where it is written, whether that
  machine can be reached, and whether its gerdr is open. It stays on the sidebar
  with the machine away, as it last was.
- A feature's page offers the same buttons on any machine. Pressing one that
  changes it moves the feature here first (Take over does only that), and then the
  press goes on, or says the feature changed on the way. Ship pressed before the
  feature's code was read here, as just after a move, says so and asks once it
  is. Its diff and files take no
  comments or ticks until then. While it moves, the page and a tasks row with Stop
  say so. Files and commits come, and what isn't committed there keeps it there
  until it is. Work on a worker goes on and is followed from here. What runs in the
  writer's own tabs stays there, so while it works the press says to wait; at rest,
  its tab stays there, and its chat goes back on that machine. A sandbox running
  there keeps the feature there too; one on a worker goes on, and comes along. The old writer shows the feature from the new
  one if connected to it. With the new one saved but out of reach, it shows the
  feature as it left, written there, until that machine is back and tells of it;
  with that one not saved, it says so. A move made while gerdr was closed is told
  once, at the next start, the same way.
- A gerdr open on the writer has to agree. When it doesn't answer, or the machine
  can't be reached, a dialog asks, as what happens there from then on is kept aside
  (a toast, the "!" badge and the file named there), its commits staying on its
  branch. Once both can be seen, the record moved most often stands.
- A terminal of such a feature opens here on request as well. One on a worker
  takes the terminal, as any Show does. One in the writer's own session only
  looks: that machine's gerdr keeps it, and keys go nowhere. A feature's code comes
  here once it is opened, by commits: what isn't committed there doesn't show.
- A sandbox runs on the machine writing its feature, or on the one Manual test's
  page picked: that one needs Docker or Podman, pasta and the project's containers
  running, as those are what's copied, and its page says what it found none of.
  Podman's compose can be Docker's or podman-compose; a sandbox's copy runs under
  the same one as main's. Its setup runs there first. It stays there until it is
  removed: its data is there.
- A sandbox has its own localhost. The ports in the project's
  `workflow.sandbox_outside` (the Sandbox section of the project settings, the
  home project's) lead out of it to the same ports on its
  machine, from its next start:
  a service of another project, running in its own workspace, is then reached at
  the same URL from inside, by the app's commands and its browser alike. Those
  ports are no app port of the sandbox's, are never reported out of reach, and
  are not given to its copies; a copy that has one stops the start with a
  sentence naming both. The sandbox's card says where each leads. A service
  listening on one address family only (127.0.0.1, not ::1) resets the other,
  so `localhost` may fail inside where `127.0.0.1` works.
- A sandbox says which gerdr started it. Each time a machine connects, gerdr looks
  there for sandboxes whose feature is gone. Each one stays as a row in the tasks
  panel, with Remove, which asks; a toast offers this gerdr's own once as well.
  Another gerdr's shows only when that gerdr isn't connected here and hasn't been
  on that machine for two days, and the row and the question name it: it may still
  want it. Removing a machine that holds this gerdr's sandboxes asks first and names
  them; they stay there, and adding the machine again reaches them, or removes those
  of features already removed.
- A gerdr connecting to a machine leaves word there of who it is and where it came
  from, and refreshes it hourly while connected. A gerdr open on that machine that
  doesn't know it offers once, by a toast, to add it back: each shows only the
  features of machines it added. Add opens the connect dialog filled in.
- Any gerdr showing its feature says how it stands, and can open its app, show its
  terminals, and stop, restart, reset or remove it, with no need to take the feature
  over. A gerdr open on the writer does that, so its record says so. With none open,
  Stop and Remove go to the sandbox's machine directly, and Restart and Reset say to
  open gerdr there. Starting one is a change to the feature, so it moves the feature
  here first, as any press does.
- Open app opens the app's ports here under
  the same numbers, for as long as a page on `localhost` shows in the feature's
  workspace and the link is up. A port taken here is said by name, on the "!" badge
  too, and a page never opens on it. Show terminals only looks, as above. Anything
  on this machine can reach those ports while they are open, as with `ssh -L`.
- A sandbox on this machine opens to the network only when asked, and asks
  first: anything on the network then reaches its app and its copy of the
  data. Its app's ports open on this machine's network address under the same
  numbers, so the addresses its commands print (Expo's QR code) work on a
  phone. A port bound to loopback only (a debugger on 127.0.0.1) stays off
  the network, and an app listening only there is told to listen on 0.0.0.0. `{lan_ip}` in `workflow.sandbox_env` is that address, for an app's
  API URL. A port something here holds is said by name, on the "!" badge too.
  Its page says it is open in the warning colour. It closes when the sandbox
  stops or starts again, and with gerdr.
- A line gerdr types to an agent and finds still in its input box gets Enter
  again, up to six times over about four minutes. Only then is the user told.
- A stage agent that waits on the user has its card on the stage's page
  framed in the warning colour on a tint of it, its status bold in that
  colour: it asked something, waits for its prompt, or sits idle with its stage's work not done. Its pane's last lines on the card
  are in the text colour then, as they hold what it asks.
- Work sent to an agent (findings, review comments, failed tests, Make
  fixes), by the user or by gerdr, doesn't take the screen: the agent is told
  it in its tab behind the page. Only an agent that waits for the user to
  send its prompt has its tab shown. Either way the stage's node on the
  rail and the page of the stage the feature is at say the agent runs again or
  waits, with a way to its tab. While that work is under way the rail reads as
  turned back: done stages from Build on go grey, as they ran once, and a line
  runs from the stage that asked back to Build. The stages before Build stay
  as they are, as fixes don't touch what they made. A stage whose mark went
  stays grey until it is marked done again, so it doesn't read as one that
  never ran.
- A loop back from Verify (Manual test's fixes, a base update) shows as a
  round, not a toast: every stage it passes is titled "<Stage> · after fix
  round N" with one line saying why and where it ends, the rail's line runs
  from the stage that turned it to the stage the flow is at, and back there
  the page says its marks are kept and it is to be marked again.
- Fixes are planned first (Plan fixes, the primary, Enter included) on
  every page that sends them, and in the AI review toast, so the user reads
  the plan before any code changes; Make fixes, a plain button beside it,
  skips the plan. One rule takes Make fixes away: what the user wrote as an
  instruction (an edited fix, an item or a comment of their own) goes
  through a plan, and the page says so in plain words ("Your own words are in
  these fixes …"). A failure's note only says what went wrong and needs none.
  Manual test is the exception: its Make fixes takes the user's own issues
  too, for quick prototyping where they let the agent do as it sees fit.
- Build's page keeps a "Verify failures" section for the fix rounds Verify's
  failures started: what the newest one was sent, then a line for each older
  one (its run, its agent, how it stands, how the next run went). It only
  reads: the full output is on Verify's page, the ticks in the list below it.
  A fix round has one name everywhere, "Fix round N", N counting the feature's
  rounds: its card, its plan's tab, its buttons ("Send fix round N again"),
  the activity and the rows it changed. Its card's meta line says which stage
  asked it and that the Build agent makes it. Each round and each fix group
  of it gets a fresh agent of the pick ("Agent per group", the default, so
  no chat grows over the rounds), or the Build agent open writes its plan
  and makes every group ("One agent"); between groups gerdr asks only when
  the other may be better (under `[fixes] keep_below`, or One agent full),
  fixes sent again leave a full agent for a fresh one with no ask per group,
  and an ask unanswered for `ask_wait` (2:00) goes on as the switch says,
  counting down; Esc holds it for the user;
  the fixes' agent card says "next fixes: this agent" or "next fixes: a fresh
  …". An open Claude Code, Codex or Cursor agent's card also says how full
  its context is, as its transcript (Cursor's chat database) last told
  ("context 84k / 1M", "nearly full" from 80%); the fixes' card says
  nothing of it while Agent per group is picked, as the fixes don't go to
  that chat.
  Its plan opens by "Open plan",
  shown only when an agent wrote one. On Verify's, AI review's, Code
  review's and Manual test's pages a round open (in progress) is on top,
  unfolded, over the agent's card; then the page's own work (checks,
  findings, comments, criteria); then the rounds over that the run on the
  page asked for; then "History", newest first: each earlier AI review run
  followed by the rounds it asked for, drawn in under it, or on the other
  pages the rounds over. A round's meta says the AI review run it came from
  ("from run 5"); Verify's says its failed run. What is in the history
  starts folded. Build's page has the newest round on top
  and Build's own milestones under the rounds; until the build log lists any,
  the plan's milestones show there unticked, saying what happens to them. A round shows in it from its
  start: how it stands at first, the plan's fixes unticked once the plan waits.
  Build doesn't wait for the user between milestones: they tick off as their
  commits land, and what the agent is at work on blinks while it works (several
  at once when subagents build them). A milestone gate only opens for an agent
  that stops with some left and gets no further when told to go on.
  Setup goes last on that page; a failed setup is still said by the status at
  its top.
- Work running on a feature off the thread (setup, checks, code graph,
  sandbox, ship…) shows on every page of its feature tab, in a card under the
  rail, which stays put: a row each, with a spinner, a lowercase word, what it does now, a
  bar when it counts steps, how long it has run, and the buttons its stage's
  page has for it (Log, Stop). A row goes to that stage's page. Work shows
  there only once it ran 300 ms; past three rows the card counts the rest.

## Words

- Project: the top level (one store file, one herdr session). Workspace: a
  folder or app inside a project. Never use one for the other.
- "Settings" for the config file, everywhere.
- An ellipsis ends a label only when more input follows (a dialog or a
  picker), not when a panel opens.
- Help labels start with a verb ("Open inbox", "Close tab").
- Toast and status text has no full stop; form errors are sentences.
- Status words: lowercase where drawn inline (bars, pills), sentence case in
  tooltips.

## Look

- Tokens in `chrome/consts.rs`: `POPUP_RADIUS` for popup corners,
  `ROW_HIGHLIGHT_RADIUS` for list row highlights, `DIALOG_WIDTH` for modal
  dialogs. One hover style: the selected row in `selected`, a hovered row in
  `element`.
- The stage viewed on a feature's rail stands on a band in `selected` that
  runs down to the rule under the rail, with a bar in the accent on the rule,
  like a tab over its page. The ring round its node shows only while the keys
  are on the rail.
- One scrollbar (`chrome/thumb.rs`), one button painter
  (`Painter::button`), one query field with the magnifier.
- A feature page has one filled primary button, at the right end of the
  page's bar, whatever card it acts on (`StagePage::primary`). The bar
  (`FeatureTabLayout::page_bar`) is the row right over the page with the
  stage's title and the buttons no card holds; it doesn't scroll, and Code
  review's page under the rail has it too, with the review's buttons, and
  the review has no header row of its own there (`ReposView::no_header`).
  The bar's buttons change under the pointer as the page goes on: the
  second press of a double click on another button than the first took
  is dropped (`other_button_again`). A
  card's own primary (an agent's, a finding's, a round's, a repository's on
  Ship) shows on the bar, filled, and on its card, plain: an agent's card
  always has its Show agent. While a note is written, Save
  is the primary. The rare
  ones (Start over…, Set up again, Commands…, a stopped sandbox's Remove
  sandbox…, and the feature's Open tab, Copy path, Stats, New
  feature…, Abandon) are rows of the header's `⋯` menu (`StagePage::menu`,
  `in_menu` in `features/page_view.rs`). A running sandbox's Reset data… is a
  page button: it is used between tries. A row of buttons has one style: a quiet one
  beside outlined ones is outlined too. A page with nothing run yet says
  what happens next (`next_section`). The tab's contents keep to 1760 px,
  centred.
- An agent's chat is painted as a doc tab is (`page_palette()`, on its
  `elevated` ground) and takes its cards from `chrome/cards.rs`, as the
  feature page does: the user's words fill the column on the accent's tint
  with its stripe (as a comment on a finding), the panel of an agent that
  waits on the user is the waiting agent's card (yellow border), and the
  reply box is one card with its row of buttons, Send its one filled. Over
  a chat, the pane bar names the chat (agent, title, folder) in place of
  the command, which its tooltip keeps, and says where the agent stands in
  `Standing`'s word and colour, the turn's clock after "working". A turn's
  steps hang on a rail (2 px in `border`, as the stage rail's lines): each
  step's node in its fold mark's place, grey when done, red when failed,
  blinking while it runs; words at its depth end it. Plans and asks are
  cards, and keep their fold marks.
- `[ui] motion = "full" | "reduced" | "off"`: blinking dots and pulses only
  with "full"; fades only with "full" or "reduced" (see `anim::motion`).
- Text meets 4.5:1 contrast, marks and dots 3:1, in both themes.
- One word and one colour per state, the same on the rail, the sidebar's
  cards, a stage page's lines and cards, agent cards, toasts and the activity
  (`chrome::Standing` in `chrome/theme.rs`; `NodeMark`, `CardTone`,
  `CheckTone`, `Dot` and `Palette::status` take their colours from it):
  "your turn" yellow (the warning colour), "working" blue (the accent),
  "failed" or "blocked" red (the error colour), "done" green (the success
  colour), idle grey. A stage that failed or is blocked (`stage_failed` in
  `features/status_lines.rs`) is red on all of them. A stage agent says whose turn it is
  and, when it's the user's, why ("your turn · it stopped before brief.md was
  ready"), from `stages::agents::agent_standing`, which the rail line, the
  sidebar card and the agent card all read. A decided card (accepted, to fix)
  is marked in the done colour, never in the selection's accent.
  Toasts keep to it: a file or plan ready for review is the user's turn, a
  warning (yellow); a stage done a success (green); a failure an error (red).
- Severity is a pill before the item's title (`pill_inks` / `pill_mark` in
  `chrome/features.rs`): high filled with the error colour, medium with its
  own orange (`Palette::medium`, apart from the yellow of "your turn"), low on
  the element colour, the user's own tinted with the accent. Each severity has
  its own mark (triangle, diamond, ring), so colour is never the only sign.
- Approving a stage logs one line, "Plan approved" ("Build done: …" when gerdr
  marks it), and its toast says that line and what comes next ("Plan approved
  · Plan review is next", `features::done_toast`).
- The "Needs you" list and the inbox's count hold only what is the user's
  turn: gates, agents asking something, failed test runs, errors not looked
  at, reviews asked for. A finished agent is listed in the inbox, not counted.
- AI review's and Plan review's pages share one layout
  (`features/review_page.rs`): the agent's card, what the stage made (Plan
  review's final plan), a summary (its run past the first, a pill per
  severity saying how many are still to decide, faded once none is, that
  goes to its first card; a bar of how many are decided, wanted in the done
  colour and refused muted after it; the "all open" button), then the cards,
  grouped under headings once there are two groups: "To decide", then
  "Decided", then "Dismissed" ("Rejected" on Plan review), each with
  the user's own first, then by severity; then the history (earlier reviews and their fix
  rounds). No heading per severity: the
  pills and each card's pill say it.
- A review card says where it stands in a word on every card ("to decide"
  too, bold in the yellow of "your turn", with a yellow stripe down its
  left edge; "to decide · commented" once the user commented on it), and
  folds to its line once decided, whatever the decision, so what is left
  to decide stands out; selected, it opens. Undecided, its decision and
  its refusal (Fix and Dismiss…, Accept and Reject…) sit at the right of
  its title row, outlined, the rest under it. Its first button is the
  decision (Fix, Accept; Reopen once decided, the one word for taking any
  decision back), the page's one primary while the keyboard is on the
  cards: filled on the page's bar, plain on the selected card. The same order holds on a flag in the plan
  or the diff: decision, comment, edit, refuse. Pressing a card's button
  selects the card. A card the latest run raised, past the first, says so:
  "new in run 2", "changed in run 2", "raised again in run 2". The user's
  wording of a change shows over the reviewer's, which stays to read.
- A page's buttons for its items stay while they can be decided, greyed
  with why once there is nothing for them to do, so none shifts: Fix all
  open / Accept all open, Review in diff, Ask reviewer. A card's Comment
  becomes Edit comment in its place once written. Manual test's Mark passed
  sits last before the primary, greyed with why until every criterion
  passed; the primary is what to press next (Plan fixes, Start sandbox…). Ask reviewer waits,
  greyed, for the reviewer's answer once asked, and the page says so. Skip
  review is offered only while suggestions are still to decide. The plan's
  "Review in plan" tab (one name for its button, tab and heading) greys its
  final plan button by the same rule as the page.
- The words for where a finding (or a comment sent to Build) stands, on
  every surface: "to decide", "to fix", "in fix plan" (its plan is written
  or waits), "being fixed" (the fixes went), "fix made", "fixed" (the next
  review didn't raise it), "dismissed". A question answered says
  "answered", and answering it accepts it.
- A file's toolbar under review has its one filled button rightmost: Send
  back once a comment is written, else Approve (on a fix plan: Make fixes).
  The diff's title buttons carry their `ButtonStyle`, set where the view is
  made (`chrome::mark_primary`), not guessed by the painter. Code review's bar over the
  page does the same: Plan fixes past a greyed Approve while comments wait.
- A diff's line actions sit right after the line's text, and over several
  lines say how many ("Copy 17 lines"). A decided finding or suggestion in a
  diff shows its first line. Back on Code review after fixes changed files
  already viewed, it opens on what changed since the last review (Shift+A
  or All changes for the rest): a file viewed and committed again shows only
  its diff since the blob viewed, the files viewed and unchanged open
  folded, and a file's line in the list says "changed" when another blob
  was committed since viewed. Edits not committed don't make it changed: it
  says "not committed".
