# Agent integrations

What gerdr knows of each agent CLI lives behind one trait, `Integration`
(`src/agents/integrations/mod.rs`). Each agent implements it in a folder of
its own. Code that two agents share goes in
`src/agents/integrations/common/`. This is the guide for adding an agent or
changing one.

## The shape

- **`Integration`** has a method for each thing gerdr can do with an agent.
  Every method but `kind` and `label` has a default, and the default means
  "this agent doesn't have that".
- **`of(kind)`** gives the integration of an `AgentKind`, and
  **`by_command(command)`** the one a command starts, by its program's name
  (`Plain` for a CLI gerdr has no integration of). **`ALL`** lists every
  integration in the order the launcher offers them. Code that has to ask
  every agent loops over `ALL`: the hook subcommands and the ACP host in
  `src/main.rs`, hook installs in `src/chat/live/serve.rs`, plan menus in
  `src/panes/herdr.rs`, side panels in `src/chat/btw.rs`, the launcher's
  agents in `src/agents/cli.rs`, and the version check (`check_screens`).
- **`Caps`** is what a chat offers, all in one. `caps()` builds each field
  from the other methods, so an agent never writes it by hand.

The chat's UI is `src/chat/view.rs`, `src/chrome/agent_chat.rs`,
`src/phone/mod.rs`, `src/phone/agent_pane.rs`, `src/phone/control.rs` and `assets/web/`. It reads
only these:

- `Caps`
- `chat::Item`s, from the agent's parser
- `LiveEvent`s, from its hooks or plugin
- `Menu`s, read off its screen

So every agent's chat looks the same, and a feature shows for each agent that
has it. Of `Caps`, the UI checks `chat`, `modes`, `model`, `effort`, `side`,
`suggests` and `context`. `earlier` only describes the chat, for
`docs/chat-agents.md`: the reader itself says when there are earlier
messages. Asks, questions and plans have no field. They come as live `Ask`
events, and the UI acts on those. The test `the_ui_names_no_agent` in
`src/agents/integrations/mod.rs` fails when one of the UI's files, or
`src/chat/btw.rs` and `src/chat/menu.rs`, names an `AgentKind::` variant or
an agent's name outside its tests.

A path below that doesn't start with `src/` or `assets/` is under
`src/agents/integrations/`.

| Folder | Agent |
|---|---|
| `claude/` | Claude Code |
| `codex/` | Codex |
| `opencode/` | OpenCode |
| `cursor/` | Cursor CLI |
| `cursor_acp.rs` | Cursor CLI over ACP, through gerdr's ACP host (`cursor-acp`) |
| `pi/` | pi |
| `antigravity/` | Antigravity CLI (agy) |
| `plain.rs` | an unknown agent: all defaults |

## The trait, method by method

### Identity

| Method | What gerdr does with it | Default |
|---|---|---|
| `kind` | Which `AgentKind` this is. | required |
| `label` | Its name in the stats panel and the model picker: "Claude Code". | required |
| `herdr_target` | herdr's name for its integration. When herdr names no chat for a pane, the problem gerdr shows names it: that integration isn't installed. | `kind().name()`; `None` means herdr doesn't know it |
| `screen_on` | The CLI version its screen was read from: `SCREEN_ON` in its `screen.rs`. Once a run, `check_screens` asks `<command> --version`, and a problem says when the two differ. | `None`: not checked |

### Finding a chat

| Method | What gerdr does with it | Default |
|---|---|---|
| `store` | `Lines` (a transcript that grows) or `Database` (rows read whole). Sets `Caps::chat` and `Caps::earlier`. | `None`: gerdr doesn't read its chats, and the pane says so |
| `guesses` | A pane's chat can be found by folder and start time when herdr names none. The chat's pane bar then says it may be another chat. | no guessing |
| `backfill_by_time` | When a feature's AI work from before it was kept is backfilled, a run's chat whose id wasn't kept is still found by time. | not found |
| `find` | A stage run's chat, by id, else by folder and time in a span, skipping claimed ones. | `Ok(None)` |
| `find_pane` | The same, for a chat in a pane. Cursor finds by time only here. | `locate::find_in`, which calls `find` |
| `transcript_at` | herdr's transcript path, made real, if the path is one of the agent's. | not its own |
| `transcripts_under` | Folders where its transcripts are written. A path named there that doesn't exist yet is a chat not written yet. | none |
| `id_in_path` | The chat id in a transcript's file name. | the file stem |
| `remote_script` | Shell lines that list the chat on another machine. | not kept from there |
| `remote_guesses` | That script lists chats to pick one by time. | it doesn't |
| `staged_store` | A chat pulled from another machine is a `store.db`, not a transcript. | a transcript |

### Reading it

| Method | What gerdr does with it | Default |
|---|---|---|
| `parser` | A fresh `Box<dyn Parser>` for each chat read. `Reader` (`src/chat/parse/mod.rs`) feeds it lines or rows. | reads nothing |
| `db` | For a `Database` store: a `DbChat` that reads what changed since the last read, and hands its rows to `Parser::rows`. | `None`: not a database chat |
| `subagents` | Called on every read. Feeds the reader what subagents wrote in files of their own (Claude, Codex, agy), through `SubFiles`. | none |

`Parser` (in `mod.rs`) holds only what this agent keeps of its own. What
every agent keeps is in `Builder`, which each method gets.

| `Parser` method | Called for |
|---|---|
| `line` | each JSON line of a `Lines` transcript |
| `rows` | all rows of a `Database` chat, in order, each time they change |
| `sub_line`, `subagent` | a subagent's lines, read into its own reader |
| `model` | the model the chat's lines last named |
| `effort` | the effort the chat's lines last named |
| `named_subagents`, `unfound_subagents`, `subagents`, `take_subagent` | subagents that are conversations of their own, matched to the call that started them (agy) |

`DbChat::read` reads what changed in the database. `DbChat::rows` gives the
rows as `Parser::rows` takes them. `DbChat::others_changed` says that what
it reads beside its database changed, so it is read again (Cursor's
subagents, each in a `store.db` of its own). See `cursor/db.rs` and
`opencode/db.rs`.

### Model and effort

| Method | What gerdr does with it | Default |
|---|---|---|
| `model_switch` | `Typed`: gerdr's picker types `/model <id>`. `OwnMenu`: `/model` opens the agent's menu, mirrored in the chat and on the phone. Sets `Caps::model`. | `None`: no picker |
| `offers` | The models a `Typed` picker, or a stage's model picker, lists. It is given the list its CLI or app listed, as last read. | none |
| `own_model` | The first row, back to the agent's own choice (Claude's Default). | none |
| `models_read` | The offers are read from the CLI, by `list_models`, off the event loop (`src/features/stages/models.rs`). gerdr reads them once for the desktop and the phone. | a fixed list |
| `list_models` | Runs the CLI to list its models, for one that `models_read`. | lists none |
| `reading_hint` | What the picker says while they are read, or when the read failed. | "Reading its models…" |
| `model_hint` | What a model picker says over its list, for a stage, an agent started now or a chat (`PickedFor`): what switching does to the agent's default. | the picker's own words |
| `model_menu` | The agent's model or effort menu, read off the bottom of its screen, as a `Menu`. The reader sets `Menu::search` and `Menu::sideways`. | no menu |
| `model_on_screen` | The model its screen says it is on. | not said |
| `model_in_chat` | The model the chat is on, read after each read of the chat. | not said |
| `model_now` | The same, without a reader, for the phone. | not said |
| `pane_transcript` | The transcript of a pane's chat, for its model, and for its words when herdr keeps no scrollback (alternate screen). | none |
| `effort_switch` | How the chat's effort picker (Alt+Shift+E) switches it. `Typed`: gerdr's list of `efforts`, and it types `/effort <level>`. `OwnMenu`: `effort_line` opens the agent's menu, mirrored as the model's is. Sets `Caps::effort`. | `None`: no effort picker |
| `efforts` | The levels a `Typed` picker lists, and those `--effort` takes. | none |
| `effort_line` | The line that opens its own effort menu, and whether that line opens its model menu, with the effort one step on (Codex's `/model`: Enter on the model it is on). Unless it is the model menu's, that line typed bare in the reply box opens the effort picker. | none |
| `effort_on_screen` | The effort its screen says it is on. | not said |
| `effort_in_chat` | The effort the chat is on, read after each read of the chat. | `Parser::effort` |
| `effort_now` | The same, without a reader, for the phone. | not said |

### Modes

| Method | What gerdr does with it | Default |
|---|---|---|
| `modes` | The modes Shift+Tab steps through, in order. They show under the reply box, on desktop and phone. Sets `Caps::modes`. | none: no switcher |
| `mode_shown` | The mode its screen shows, from its last rows that aren't empty, last first. | not read |

### Plan menu

| Method | What gerdr does with it | Default |
|---|---|---|
| `plan_menu` | The menu it waits on under a plan: its question, its "keep planning" choice, and that choice's key. A line sent there leaves the menu first (`src/panes/herdr.rs`). | no such menu |

How a plan review goes back isn't the agent's to say. While a plan `Ask` of
its waits, the review denies it with the comments. Else a line names the
review's file (`send_plan_back` in `src/chat/plan_review.rs`).

### Suggestions

| Method | What gerdr does with it | Default |
|---|---|---|
| `suggests` | Its screen suggests what to say next. gerdr reads it while the agent is idle. Sets `Caps::suggests`. | no |
| `suggestion` | The suggestion read off its screen rows. Left fills the reply box with it, and the phone shows it as a chip. | none |

### Commands

| Method | What gerdr does with it | Default |
|---|---|---|
| `builtins` | Its built-in commands, for the `/` menu. | none |
| `disk_commands` | Its commands, prompts and skills on disk for a folder, added to the `/` menu. | none |

A `compact` or `summarize` among its `builtins` gives its chat the Compact
button (Alt+Shift+C), which sends that line (`compact_line` in
`src/chat/commands.rs`). A `btw` among them needs a `side_panel`: the test
`caps_say_what_each_chat_offers` checks the two go together.

### Side questions

| Method | What gerdr does with it | Default |
|---|---|---|
| `side_panel` | Its `/btw` panel, as a `SidePanel`: the marks `src/chat/btw.rs` reads it off the screen by. Sets `Caps::side`, which turns on side questions. | `None`: it takes none |

A `SidePanel` is static data:

| Field | What it is |
|---|---|
| `footers` | What its footer says, on its first row: where the panel ends |
| `frame` | The marks of its frame, left of its rows |
| `question_end` | What its question row ends with past the question (OpenCode's `esc`) |
| `scroll_marks` | The marks at the end of the rows past which it scrolls (Claude's `↑`, `↓`) |
| `braille` | It spins a braille spinner while it answers |
| `stars` | The marks it spins before a word that goes on (`✽ Answering…`) |
| `expand` | What its footer says when the answer is cut, and the keys that show the rest |

The pane's agent is known when gerdr follows a side question, so its panel
is read by its own marks only. `src/panes/herdr.rs` checks for any agent's
panel, by all of them (`btw::panel`).

### Live (hooks or plugin, asks)

An agent tells gerdr what happens as it happens, as `LiveEvent`s on gerdr's
socket (`src/chat/live.rs`): the chat it holds, a tool starting and ending,
a turn's end, an ask, an ask gone. There are three ways in.

- **A hook subcommand** (Claude, Codex, Cursor, agy). The agent's hooks run
  `gerdr <agent>-hook`. `run_hook` reads the payload with `hook::pane_input`,
  turns it into a `What`, and sends it with `hook::tell`. For an ask, it
  prints the chat's answer the way the agent takes it.
- **A plugin of gerdr's** (OpenCode's TUI plugin in `assets/opencode/`, pi's
  extension in `assets/pi/`). It talks to the socket itself. `install_live`
  writes it.
- **gerdr's ACP host** (Cursor over ACP) tells gerdr itself. See "Agents
  over ACP".

| Method | What gerdr does with it | Default |
|---|---|---|
| `hook_command` | The subcommand its hooks run. `src/main.rs` runs `run_hook` for it and exits. | no hook |
| `run_hook` | Read the event, send it, and end. | nothing |
| `install_live` | Add gerdr's hooks or plugin under a home folder, if the agent is installed, with `common/install.rs`. Runs once a run, unless `[ui] agent_hooks = false`. Each file changed comes back for the Undo toast. | nothing installed |

The events do the work. An `Ask` shows Allow and Deny. An `Ask` with
`questions` shows a question card. An `Ask` with `plan: true` is a plan
waiting to go ahead: the plan card's review sends a deny. The agent decides
`plan`, so the UI never compares tool names.

### Stats (context, usage)

| Method | What gerdr does with it | Default |
|---|---|---|
| `has_context` | Its chats say how full the context is. Sets `Caps::context`. | no |
| `context_in` | The context from the end of a transcript: "context 84k / 1M" under the chat's reply box, on the phone and on the agent card. | none |
| `context` | The same from the chat's path. Override it for a chat that isn't a transcript (Cursor's `store.db`, OpenCode's database). | `context_in` on the file's tail |
| `usage` | The messages of a transcript with their tokens, for the stats panel. | none |

### Starting it

These are read where gerdr starts an agent: the launcher
(`src/agents/cli.rs`), a feature stage's command line
(`src/feature/agents.rs`), the stage chips and Discover
(`src/features/stages/agents.rs`), and the model picker
(`src/nav/switcher.rs`). An agent whose methods all keep their defaults
starts as any CLI does: its first message as its last argument, no flag, no
going back to its chat.

| Method | What gerdr does with it | Default |
|---|---|---|
| `command` | The program that starts it, and its `[agents]` key. The launcher offers it, named by `label`, once it is installed; `by_command` finds it by it. | none: not offered, not known by command |
| `acp_server` | Its ACP server's program and arguments: gerdr run by its `command`'s name is its host (see "Agents over ACP"). | `None`: not over ACP |
| `asks_trust` | It asks to trust a new folder: it is started with `--trust`. | no |
| `adds_dirs` | It takes `--add-dir`, and its first message after `--`: it can be told what to do as it starts, so it can run Discover. | no |
| `add_dirs` | How its command is allowed into a feature's folders. Claude's go in `--settings`. | one `--add-dir` each |
| `adds_roots` | It also gets each repository of a folder that holds several, and the main checkouts of the others (Cursor). | no |
| `takes_model` | It starts on a model with `--model`. | no |
| `picks_model` | A stage's model can be picked for it. | `takes_model` |
| `takes_effort` | It starts on one of its `efforts` with `--effort <level>`, for that session only: a stage's effort can be picked for it, and its chat gone back to is told it again. | no |
| `resumes` | gerdr keeps its chat's id, to go back to it with `--resume <id>`. | no |
| `new_chat` | The words that make its new chat's id known, kept beside the prompt, for one that `resumes`. | none |
| `retells_model` | Gone back to, its chat is told its model again. | no: it keeps its own |
| `runs_stages` | A feature's stages are offered to it. | `resumes` |
| `launcher_script` | Where its launcher's own words end in what its process shows, so a rerun leaves them out (Cursor's node script). | none |
| `runs_as` | A command runs it by another name (Cursor's `agent`). | no |
| `run_model` | The model a stage's chat ran on, by the id `new_chat` kept, for the stage's card. | not said |

Icons aren't here: `AgentIcon` (`src/agents/icons.rs`) also covers CLIs gerdr
has no integration of, and goes by the names herdr calls agents by.

## What a parser must produce

A parser turns what the agent wrote into `chat::Item`s (`src/chat/mod.rs`),
through `Builder` (`common/build.rs`).

| Item | Rule | Builder helper |
|---|---|---|
| any | Its id comes from the transcript: a message's id, a call's id, `<id>.<n>` for a message's n-th part. It must stay the same when the chat is read again, since folds go by it. `line<n>` (`b.lines`) only for lines with no id of their own. | |
| `User` | What the user typed, with its time. | `push` |
| `Assistant` | Markdown. Parts of one message join into one item. | `answer(message, id, at, text)` |
| `Thinking` | Trimmed. Nothing is pushed when it is empty. A bold first line (`**…**`) heads its row. | `thinking(id, text)` |
| `Tool` | Name, one-line gist, input, and its result once it comes. | `push_call(call, at, item)`, then `fill(call, ToolOut)`; `gist`, `arg_gist`, `input_text`, `cap` |
| `Edit` | A file's path and its change. When there isn't both, it is a `Tool`. | `edit_or_tool`, `change`, `flat_edits`, `capped` |
| `Plan` | A plan's markdown, and its file if it has one. A plan handed over again (plan mode's file, then its ask) shows once. | `plan(id, path, text)`, `plan_item`, `is_plan_file` |
| `Subagent` | A subagent's work, in the place of the call that started it, with id `agent:<call>`. Its items come from a reader of its own in `b.subs` (`Sub::new`), copied in by `sync_subs`, or are built whole from rows (OpenCode). | `Sub`, `sync_subs`, `knows_call` |
| `Note` | What gerdr says in the chat's place. | `INTERRUPTED`, `COMPACTED`, `cant_show(kind)` |

`Reader` adds a note itself for a line that isn't JSON. It skips a cut first
line, since reading can start mid-file. Text parts of message content come
from `texts`, and a tag's text from `tag`.

## The common helpers

| File | What | Use it when |
|---|---|---|
| `common/build.rs` | `Builder`, `Sub`, the item helpers above, the note texts, the output caps (`MAX_LINES`, `MAX_BYTES`) | writing a parser |
| `common/files.rs` | `stamp`, `with_wal` (a database and its WAL as they are now), `first_line`, `json_lines`, `lines_back` (a tail's JSON lines, last first), `read_at`, `whole_end`, `SubFiles` (subagents' transcripts as they grow) | finding chats, reading context and usage, reading subagent files |
| `common/find.rs` | `found` (a `Found` with nothing more), `subdirs`, `files_under`, `FIRST_LINE`, and a database's rows as JSON: `rows_json`, `rows_of`, `columns`, `pretty` | writing `find.rs` |
| `common/pick.rs` | `Begun`, `nearest`: of chats with a start, the one in a run's folder and span, nearest in time | finding a chat by folder and time |
| `common/screen.rs` | `asked`, `choice` (a model menu's rows), `wide_split`, `col_of`, `cut`, `style_at` (cutting rows by column), `CYCLE` | writing `screen.rs` |
| `common/commands.rs` | `md_files`, `sub_dirs`, `tree`, `skills`, `named_skills`, `read_md`, `one_line` | writing `disk_commands` |
| `common/hook.rs` | `input`, `pane_input`, `tell`, `MAX_INPUT` | writing `run_hook` |
| `common/install.rs` | `install` (a file changed once, for Undo), `Changed`, `undo`, `with_key` (one key of the user's JSON set, the rest as it was), `with_hooks` (gerdr's hook for each event in a Claude-style `"hooks"`: Claude, Codex), `hook_command`, `is_gerdr_command` | writing `install_live` |
| `common/launch.rs` | `add_dirs`: one `--add-dir` for each folder | the default `add_dirs` |
| `common/acp/` | the ACP host (`host.rs`), its log's paths, kept models and commands, and status row (`mod.rs`), the log's parser `AcpLog` (`parse.rs`) | an agent over ACP |

A few shared helpers stay outside `common/`, since the rest of gerdr uses
them too. `src/ai_work/locate.rs` has `plain_id` and the date helpers
`civil` and `iso_secs`: the finder and `chat::source` check ids with
`plain_id` too. `src/ai_work/panel.rs` has `tool_gist`, a tool call's one
line. `src/ai_work/usage.rs` has `iso_ms` and `from_hex`, and
`src/ai_work/context.rs` has `num`, for stats.

## Adding an agent

`pi/` is the smallest full one to copy. It has a chat of lines, its own
model and effort menus, commands, a plugin and stats. Copy it and cut what
the new agent lacks.

1. **The kind.** Add a variant to `AgentKind` in `src/ai_work/mod.rs`, with
   its arms in `of` (the names it is called by) and `name`. If it keeps its
   chats in a home of its own, add that to `Homes` in
   `src/ai_work/locate.rs`.
2. **The folder.** Make `src/agents/integrations/<agent>/mod.rs` with
   `pub struct <Agent>;` and `impl Integration` with `kind` and `label`. Its
   module doc says where its chats are and where its live word comes from.
3. **The registry.** In `src/agents/integrations/mod.rs`, add
   `mod <agent>;`, its place in `ALL` (where the launcher offers it), and
   its arm in `of`.
4. **The files, in order.** Each one adds methods to the impl in
   `<agent>/mod.rs`.
   - `find.rs`: `store`, `find`, `guesses`, `transcript_at`,
     `transcripts_under`, `id_in_path`, and `remote_script` if its chats are
     kept from other machines.
   - `parse.rs`: the `Parser`, given by `parser`. Add `db.rs` for a database
     chat, and `subagents.rs` for subagents in files of their own.
   - `screen.rs`: `modes`, `mode_shown`, `model_switch`, `model_menu`,
     `model_on_screen`, `effort_switch`, `effort_line`, `effort_on_screen`,
     `plan_menu`, `suggestion`, and `side_panel` if it takes `/btw`. Its
     `SCREEN_ON`, for `screen_on`, is the CLI version its words were read
     from. Say so in a `shortcut:` comment too.
   - `commands.rs`: `BUILTINS` for `builtins`, and `disk_commands`. A
     `compact` or `summarize` there gives the chat its Compact button.
   - `live.rs`: `install_live`, and `hook_command` with `run_hook` for a
     hook. Its asks and questions come through as live `Ask` events.
   - `stats.rs`: `has_context`, `context_in`, `usage`.
   - `launch.rs`: `command` and the flags it takes (see "Starting it").
5. **Tests and fixtures.** Test each file in its own `mod tests`. Real hook
   payloads and screen captures go in `<agent>/fixtures/` (`.json`,
   `.ansi`). Run tests with `TMPDIR` outside the repo.
6. **The guard test.** `the_ui_names_no_agent` picks up the new variant from
   `ALL`. If the agent goes by a short name too (like `agy`), add it to the
   test's names. If the UI needs something new from the agent, add a trait
   method and a `Caps` field, with its row in the tests' `caps_rows`. Don't
   match on the kind in the UI.
7. **The chat doc.** Add a column for the agent in `docs/chat-agents.md`.
   In the tests of `src/agents/integrations/mod.rs`, add it to `CHATS` (the
   `Caps` table) and `STARTS` (the launch table). Run
   `the_chat_doc_says_what_caps_say` and
   `the_chat_doc_says_how_agents_start`. Each prints its table when it
   fails: paste it between `<!-- caps:begin -->` and `<!-- caps:end -->`, or
   `<!-- launch:begin -->` and `<!-- launch:end -->`.
8. **The icon.** If it has a logo, add it to `assets/agents/`, and a variant
   to `AgentIcon` with its `LOGOS` entry and its names in `from_agent`
   (`src/agents/icons.rs`).

## Agents over ACP

An agent can also be driven over the Agent Client Protocol, as an
integration of its own beside its TUI one (docs/adr/0002). `CursorAcp`
(`cursor_acp.rs`) is the one there is.

- **`acp_server`** names its ACP server's program and arguments
  (`cursor-agent acp`). gerdr run by the integration's `command` name
  (`cursor-acp`, a link to `gerdr` that `install.sh` makes) is the host
  of it in its pane: `common/acp/host.rs`.
- **The host** holds the session, writes the chat's log, tells gerdr live
  (tools, turn ends, asks with Allow/Deny) and herdr (state, how to
  resume), takes typed lines as prompts, and draws a plain view with a
  status row: `── ACP · <mode> · <model> · <state>`. Cursor's own
  questions and plans (`cursor/ask_question`, `cursor/create_plan`) go to
  gerdr as live `Ask`s, for question and plan cards.
- **The log** is gerdr's own,
  `~/.local/share/gerdr/acp/<command>/<id>.jsonl` (`Homes::acp`), described
  in `common/acp/mod.rs`. Its `Parser` is `AcpLog` (`common/acp/parse.rs`),
  the same for every ACP agent.
- **Feature stages** run on it like on Cursor's TUI: the host takes the
  stage command line (`--add-dir`, done nothing with, and the first message
  after `--`), writes a new session's id to `--id-file` for gerdr to resume
  it, and goes back to that id when the same line runs again.
- **Modes and models** go through the host: Shift+Tab steps the mode,
  `/model <id>` switches the model. `acp::shown` reads both off the status
  row. The host keeps what the server last offered beside the logs:
  `acp::models` reads its models (`models.json`) and `acp::commands` its
  commands in a folder (`commands.json`).

A new ACP agent is an integration with `command`, `acp_server`,
`store: Lines`, the `AcpLog` parser and the log's folder, as
`cursor_acp.rs` has them, and a line in `install.sh` for its link.

## Rules

- What an agent does lives in its folder.
- When two agents need the same code, it goes in
  `src/agents/integrations/common/`, once.
- The UI never matches on an agent. It reads `Caps`, items, live events and
  menus.
