# Chat features by agent

What gerdr's chat view does for each agent CLI. This doc is partly
generated. The `Caps` table is rendered from each agent's
`integrations::of(kind).caps()`, and the launch table from the methods that
start it; a test fails when either differs from the code. The rest was read
from the code on 2026-11-27, and its paths and names checked again on
2026-12-01. Tried in a live gerdr on 2026-11-27 (Codex 0.171): Codex's live
events, Allow and Deny, its hooks trusted with no review screen, its
subagent card, and its context. The rest wasn't tried live. How the agents
are built is in `docs/agent-integrations.md`.

Seven agents have a chat: Claude Code, Codex, OpenCode, Cursor, Grok, pi
and the Antigravity CLI (agy). An agent whose `store` is `None` has none: its pane
says "Chats of … show in a later gerdr" (`src/chat/source.rs`, `find`).

Cursor's CLI also runs over ACP, through gerdr's ACP host (`cursor-acp`).
That is an integration of its own, with a column in the `Caps` table; the
other tables leave it out. Its chat is the host's log. Its asks come from
the host, with Allow/Deny, and so do its questions and plans, as cards.

Grok (`grok`) is the CLI Cursor's update of 2026-12-02 switched
`cursor-agent` to. It is Cursor's agent underneath, signed in to Cursor: its
`session.sqlite` holds the blobs Cursor's `store.db` does, so Cursor's reader
reads it. While `cursor-agent` leads into `~/.grok`, Cursor and Cursor over
ACP count as not installed. Grok's column was checked against Grok 2.0.7's
files, hooks and command line, not yet in a live gerdr.

✓ = works · — = missing

## What `Caps` says

Each row is a field of `Caps` (`src/agents/integrations/mod.rs`). Don't
edit this table by hand: run `the_chat_doc_says_what_caps_say`, in the tests
of `src/agents/integrations/mod.rs`. When it fails, it prints the table to
paste.

<!-- caps:begin -->
| `Caps` | Claude | Codex | OpenCode | Cursor | Cursor (ACP) | Grok | pi | agy |
|---|---|---|---|---|---|---|---|---|
| `chat`: gerdr reads its chats | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `earlier`: earlier messages on ask | ✓ | ✓ | — | — | ✓ | — | ✓ | ✓ |
| `modes`: mode switcher | ✓ | ✓ | ✓ | ✓ | ✓ | — | — | ✓ |
| `model`: model picker | typed | own menu | own menu | typed | typed | typed | own menu | own menu |
| `effort`: effort picker | typed | own menu | own menu | — | — | typed | own menu | typed |
| `side`: `/btw` side panel | ✓ | — | ✓ | ✓ | — | — | — | ✓ |
| `suggests`: prompt suggestion | ✓ | — | — | — | — | — | — | — |
| `context`: context size | ✓ | ✓ | ✓ | ✓ | — | ✓ | ✓ | ✓ |
<!-- caps:end -->

## Every feature

| Feature | Claude | Codex | OpenCode | Cursor | Grok | pi | agy |
|---|---|---|---|---|---|---|---|
| Where the chat is read from | jsonl | rollout jsonl | `opencode.db` | `store.db` | `session.sqlite` | session jsonl | brain transcript |
| Finds the chat by folder and start time when herdr names none | — (needs herdr's name) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Earlier messages on ask | ✓ | ✓ | not needed (whole DB) | not needed (whole DB) | not needed (whole DB) | ✓ | ✓ |
| Thinking, tool and edit-diff rows | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Subagents folded into a card | ✓ (subagent files) | ✓ (each child's own rollout) | ✓ | ✓ (each subagent's own `store.db`) | — (not read yet) | — (pi has none) | ✓ |
| Plan cards | ✓ `ExitPlanMode` and plans file | ✓ `<proposed_plan>` | ✓ the Plan agent's answer | ✓ `CreatePlan` | — (not read yet) | — (pi has no plan mode) | ✓ `implementation_plan.md` written for review |
| Plan review tab with comments | ✓ | ✓ | ✓ | ✓ | — | — | ✓ |
| How a review is sent back | deny with the comments | line naming a file | line naming a file | line naming a file | — | — | line naming a file |
| A line typed on the plan menu leaves it first | not needed | ✓ Esc | not needed (no plan menu) | ✓ `p` | not checked | — | not checked |
| Live events (tool running, turn end) | hooks | hooks | TUI plugin | hooks | hooks | extension | hooks |
| Allow/Deny from the chat | ✓ | ✓ | ✓ | — (hooks can't allow) | — (Grok has no `PermissionRequest`) | no asks (pi asks no permissions) | — (hook can't tell an ask) |
| Native question cards (AskUserQuestion, `question`) | ✓ | — | ✓ (through the plugin) | — | — | — | — |
| Waiting panel (menu read off the screen) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `/` menu, built-in commands | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `/` menu, commands found on disk | commands, skills, plugins | prompts, skills (as `$name` mentions) | command dirs, `opencode.json` | `.cursor` and `.claude` commands, skills | Cursor's, plus `.grok` commands and skills | prompts, skills (no extension commands) | skills, including plugins' |
| `/btw` side questions, listed on Alt+Shift+B | ✓ | — (CLI has no `/btw`) | ✓ | ✓ | — (not read yet) | — (CLI has no `/btw`) | ✓ |
| Prompt suggestion (Left fills it) | ✓ | — | — | — | — | — | — |
| Model picker (Alt+Shift+A) | gerdr's list, types `/model id` | agent's own menu, mirrored | agent's own menu, mirrored | gerdr's list, types `/model id` | gerdr's list (`grok models`), types `/model id` | agent's own menu, mirrored | agent's own menu, mirrored |
| Effort picker (Alt+Shift+E): gerdr's list of the model's levels | types `/effort level` (low … max) | `/model`, Enter on the current model, then the level in its effort step, max and ultra behind "More reasoning…" (`models_cache.json`) | `/variants`, then the level | — (the effort is part of the model's name) | types `/effort level` (`models_cache.json`) | `/thinking`, then the level (`models-store.json`) | types `/effort level` (`agy models`) |
| Mode switcher (Shift+Tab) | Auto / Manual / Edits / Plan | Build / Plan | Build / Plan, plus the user's own agents | Agent / Plan / Debug / Ask | — (not read yet) | — | Auto / Plan / Default / Edits |
| Context "84k / 1M" | ✓ | ✓ | ✓ (window from `models.json`, else "context 76k") | ✓ | ✓ | ✓ | ✓ (no window) |
| Compact button (Alt+Shift+C) | `/compact` | `/compact` | `/compact` | `/summarize` | `/compact` | `/compact` | `/compact` |
| Compact and send (past `[chat] compact_above`, Alt+Enter the other way) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ (once its context is read) |

These work the same for all seven: image paste, file attach, pinned prompt, the
↓ button, the working row with its turn clock, lines sent with Enter apart,
and markdown with tables, code blocks headed by their language with Copy,
italic, strike, alerts, file links and images. Both pickers show in the same
panel over the reply box for every agent, desktop and phone: gerdr's own
list or the agent's menu read off its screen. The effort picker is always
gerdr's list, of the levels the agent's model has; a pick is typed, fitted
to the levels of the model on the agent's screen, or gerdr opens the
agent's own effort menu and moves its arrow onto the level of it nearest the
one picked. Codex, OpenCode and Antigravity keep a switched effort as their
default for later sessions too, as when it is switched by hand. A bare `/model` sent from the
reply box opens the model picker, as its button does, and the agent's bare
effort line (`/effort`, `/variants`, `/thinking`) the effort picker. The
Compact button sends the agent's own `/compact` or `/summarize`, whichever
its built-in commands have. The phone shows the same rows through
`src/phone/agent_pane.rs`, gated by the same checks.

## Starting the agent

What gerdr does when it starts each agent: from the launcher, from a feature
stage, or from Discover (`src/agents/cli.rs`, `src/feature/agents.rs`,
`src/features/stages/agents.rs`, `src/nav/switcher.rs`). Don't edit this
table by hand: run `the_chat_doc_says_how_agents_start`, in the tests of
`src/agents/integrations/mod.rs`. When it fails, it prints the table to
paste. It leaves out Cursor over ACP. Its column would be Cursor's, but for
its `command` (`cursor-acp`), and no `adds_roots` or `asks_trust`.

<!-- launch:begin -->
| Starting it | Claude | Codex | OpenCode | Cursor | Grok | pi | agy |
|---|---|---|---|---|---|---|---|
| `command`: its program and `[agents]` key | `claude` | `codex` | `opencode` | `cursor-agent` | `grok` | `pi` | `agy` |
| `adds_dirs`: `--add-dir`, told its first message | ✓ | ✓ | — | ✓ | ✓ | — | ✓ |
| `adds_roots`: each repository a folder of its own | — | — | — | ✓ | — | — | — |
| `asks_trust`: started with `--trust` | — | — | — | ✓ | ✓ | — | — |
| `takes_model`: started on `--model` | ✓ | — | — | ✓ | ✓ | — | ✓ |
| `picks_model`: a stage's model is picked | ✓ | — | — | ✓ | ✓ | — | ✓ |
| `takes_effort`: started on an effort | ✓ | ✓ | ✓ | — | ✓ | ✓ | ✓ |
| `models_read`: its CLI lists its models | — | — | — | ✓ | ✓ | — | ✓ |
| `resumes`: its chat is gone back to | ✓ | — | — | ✓ | ✓ | — | ✓ |
| `retells_model`: told its model again then | — | — | — | ✓ | ✓ | — | ✓ |
| `runs_stages`: offered for a feature's stages | ✓ | — | — | ✓ | ✓ | — | ✓ |
<!-- launch:end -->

| Feature | Claude | Codex | OpenCode | Cursor | Grok | pi | agy |
|---|---|---|---|---|---|---|---|
| Offered by the launcher once installed | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Can run Discover (told what to do as it starts) | ✓ | ✓ | — | ✓ | ✓ | — | ✓ |
| Allowed into a feature's folders | `--settings` folders | `--add-dir` | docs link | `--add-dir`, plus each repository | docs link (it refuses `--add-dir`) | docs link | `--add-dir`, trusted by `--settings` |
| How its chat's id is kept | `--session-id` of a new uuid | — | — | `create-chat` | `--session-id` of a new uuid | — | an empty chat made by `agy acp` |
| Stage card names the model its chat ran on | ✓ (transcript) | — | — | ✓ (`store.db`) | ✓ (`session.sqlite`) | — | ✓ (transcript) |
| Stage model picker offers | the aliases (Fable, Opus, Sonnet, Haiku) | — | — | `cursor-agent --list-models` | `grok models` | — | `agy models`, each without its level |
| A rerun leaves out its launcher's words | — | — | — | ✓ (node's flags and script) | — | — | — |
| Known by another name | — | — | `opencode.exe` | `agent`, by where it leads | — | — | — |

The agents gerdr has no integration of (Copilot, Amp, Qwen Code, Kimi,
Kiro, Cline, Mastra, Droid, Aider, Goose, Crush) start as OpenCode and pi
do: their first message as the last argument, and no flag.

## Where each row is decided

Each row comes from `Integration` methods (`src/agents/integrations/mod.rs`),
implemented in the agent's folder. The shared engine reads what they give.
Short paths below are under `src/agents/integrations/`: `<agent>/` is any
agent's folder, and `common/` the code they share.

| Feature | Trait method | Agent files | Shared code |
|---|---|---|---|
| Where the chat is read from | `store`, `parser`, `db` | `<agent>/parse.rs`, `cursor/db.rs`, `opencode/db.rs` | `src/chat/tail.rs`, `src/chat/parse/mod.rs` |
| Finding by folder and start time | `guesses`, `find`, `find_pane` | `<agent>/find.rs` | `src/chat/source.rs`, `common/pick.rs` |
| Earlier messages on ask | `store` (`Lines`) | | `src/chat/tail.rs` |
| Thinking, tool and edit-diff rows | `Parser::line`, `Parser::rows` | `<agent>/parse.rs` | `common/build.rs` |
| Subagents | `subagents`, `Parser::subagent`, `Parser::take_subagent` | `claude/subagents.rs`, `antigravity/subagents.rs`, `codex/subagents.rs`, `opencode/db.rs`, `cursor/db.rs` | `common/files.rs` (`SubFiles`) |
| Plan cards | `parser` (`Builder::plan`, `plan_item`) | `claude/parse.rs` (`ExitPlanMode`), `codex/parse.rs` (`proposed_plan`), `cursor/parse.rs` (`CreatePlan`), `opencode/parse.rs` (Plan agent), `antigravity/parse.rs` (`RequestFeedback`), `common/acp/parse.rs` (ACP) | `common/build.rs` |
| Plan review, and how it goes back | a live `Ask` with `plan` | `claude/live.rs`, `common/acp/host.rs` | `src/chat/plan_review.rs` (`send_plan_back`), `src/chat/view.rs` (`review_target`) |
| A line on the plan menu leaves it first | `plan_menu` | `codex/screen.rs`, `cursor/screen.rs` | `src/panes/herdr.rs` (`plan_menu_key`) |
| Live events | `hook_command`, `run_hook`, `install_live` | `<agent>/live.rs`, `assets/opencode/gerdr-live/tui.js`, `assets/pi/gerdr-live.ts`, `common/acp/host.rs` | `src/chat/live.rs`, `common/hook.rs`, `common/install.rs` |
| Allow/Deny | a live `Ask` | `claude/live.rs`, `codex/live.rs`, `assets/opencode/gerdr-live/tui.js`, `common/acp/host.rs` | `src/chat/live.rs` |
| Question cards | a live `Ask` with `questions` | `claude/live.rs`, `assets/opencode/gerdr-live/tui.js`, `common/acp/host.rs` | `src/chat/questions.rs` |
| Waiting panel | none, the same for all | | `src/chat/menu.rs` (`menu`) |
| `/` menu | `builtins`, `disk_commands` | `<agent>/commands.rs` | `src/chat/commands.rs` (`list`), `common/commands.rs` |
| Compact button | `builtins` (`compact` or `summarize`) | `<agent>/commands.rs` | `src/chat/commands.rs` (`compact_line`, `compact_now`) |
| `/btw` | `side_panel` (sets `Caps::side`) | `<agent>/screen.rs` | `src/chat/btw.rs`, `src/chat/pick.rs` (the list) |
| Prompt suggestion | `suggests`, `suggestion` | `claude/screen.rs` | `src/chat/view.rs` |
| Model picker | `model_switch`, `offers`, `own_model`, `models_read`, `model_menu`, `model_on_screen`, `model_in_chat` | `<agent>/screen.rs` | `src/chat/model.rs`, `src/chat/model_menu.rs`, `src/chat/pick.rs`, `common/screen.rs` |
| Effort picker | `effort_switch`, `efforts`, `effort_word`, `effort_line`, `effort_on_screen`, `effort_in_chat`, `model_menu` | `<agent>/mod.rs`, `<agent>/screen.rs`, `codex/efforts.rs`, `antigravity/efforts.rs`, `grok/launch.rs` | `src/chat/view.rs` (`chat_open_effort_picker`), `src/chat/drive.rs` (`effort_in_menu`), `src/agents/integrations/effort.rs` |
| Modes | `modes`, `mode_shown` | `<agent>/screen.rs` | `src/chat/mode.rs` |
| Context | `has_context`, `context_in`, `context` | `<agent>/stats.rs` | `src/ai_work/context.rs` |
| Launcher | `command`, `label`, `replaced` | `<agent>/mod.rs` | `src/agents/cli.rs` (`known`) |
| Command line of a stage | `adds_dirs`, `add_dirs`, `adds_roots`, `asks_trust`, `takes_model`, `takes_effort`, `efforts`, `effort_args`, `new_chat`, `prompt_flag` | `claude/launch.rs`, `cursor/launch.rs`, `antigravity/launch.rs` | `src/feature/agents.rs` (`command_line`, `allowed_into`), `common/launch.rs` |
| Going back to a chat | `resumes`, `retells_model`, `takes_effort`, `launcher_script` | `cursor/launch.rs` | `src/feature/agents.rs` (`resume_base`, `rerun_argv`) |
| Stage chips and Discover | `runs_stages`, `picks_model`, `adds_dirs` | | `src/features/stages/agents.rs` |
| Stage model and effort pickers | `offers`, `models_read`, `list_models`, `model_hint`, `reading_hint`, `run_model`, `takes_effort`, `efforts` | `claude/launch.rs`, `cursor/launch.rs` | `src/nav/switcher.rs`, `src/features/stages/models.rs` |

## Gaps

- **Codex:** its `request_user_input` questions get no card: no hook can
  answer them. A subagent's card shows its task name, not its prompt (Codex
  keeps the prompt encrypted). The hook's call id (`exec-…`) isn't the
  rollout's, so a running command joins its script's row by its command; one
  whose first line is cut short, in a script that runs more than one, still
  shows twice while it runs.
- **Context:** agy shows what its last request sent, not the window: its
  steps name none. OpenCode knows the window only for models in its
  `models.json`.
- **Plan cards:** pi has none (no plan mode). OpenCode's plan is any answer of
  its Plan agent that runs no tools, so a plain reply in Plan mode is a card
  too.
- **Allow/Deny:** Cursor and agy fall back to the screen-read waiting
  panel. Cursor's hooks can block a tool or force its own prompt, never allow
  one. agy's `PreToolUse` input doesn't say whether agy would ask.
- **Question cards:** Claude, OpenCode and Cursor over ACP only. **Prompt
  suggestions:** Claude only.
- **Waiting panel:** it reads menus whose picked row is marked `❯`, `›`,
  `>`, `→` or `▶`. Its tests only use Claude's and Cursor's menus, so other
  agents' approval menus may not read cleanly.
- **Grok:** its subagents, modes, plan cards and menu, `/btw` and screen
  check aren't read yet. Approvals stay on its screen: it has no
  `PermissionRequest` hook. It refuses `--add-dir` (2.0.7), so its
  `add_dirs` adds nothing and it reads a feature's files through the docs
  link. Its effort list is the levels most of its models
  take; each model has its own. A `cursor-agent` started by hand runs Grok
  but herdr may call it Cursor; then its pane gets no chat.
