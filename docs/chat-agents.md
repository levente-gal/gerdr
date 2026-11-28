# Chat features by agent

What gerdr's chat view does for each agent CLI. This doc is partly
generated. The `Caps` table is rendered from each agent's
`integrations::of(kind).caps()`, and the launch table from the methods that
start it; a test fails when either differs from the code. The rest was read
from the code on 2026-11-27. Tried in a live gerdr on 2026-11-27 (Codex
0.171): Codex's live events, Allow and Deny, its hooks trusted with no review
screen, its subagent card, and its context. The rest wasn't tried live. How the
agents are built is in `docs/agent-integrations.md`.

Six agents have a chat: Claude Code, Codex, OpenCode, Cursor, pi and the
Antigravity CLI (agy). T3 has none. Its `store` is `None`, so its pane says
"Chats of … show in a later gerdr" (`src/chat/source.rs`, `find`).

✓ = works · — = missing

## What `Caps` says

Each row is a field of `Caps` (`src/integrations/mod.rs`). Don't edit this
table by hand: run `the_chat_doc_says_what_caps_say` in
`src/integrations/mod.rs` and paste the table it prints.

<!-- caps:begin -->
| `Caps` | Claude | Codex | OpenCode | Cursor | Cursor (ACP) | pi | agy |
|---|---|---|---|---|---|---|---|
| `chat`: gerdr reads its chats | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `earlier`: earlier messages on ask | ✓ | ✓ | — | — | ✓ | ✓ | ✓ |
| `modes`: mode switcher | ✓ | ✓ | ✓ | ✓ | ✓ | — | ✓ |
| `model`: model picker | typed | own menu | own menu | typed | typed | own menu | own menu |
| `effort`: effort picker | typed | own menu | own menu | — | — | own menu | own menu |
| `side`: `/btw` side panel | ✓ | — | ✓ | ✓ | — | — | ✓ |
| `suggests`: prompt suggestion | ✓ | — | — | — | — | — | — |
| `context`: context size | ✓ | ✓ | ✓ | ✓ | — | ✓ | ✓ |
<!-- caps:end -->

## Every feature

| Feature | Claude | Codex | OpenCode | Cursor | pi | agy |
|---|---|---|---|---|---|---|
| Where the chat is read from | jsonl | rollout jsonl | `opencode.db` | `store.db` | session jsonl | brain transcript |
| Finds the chat by folder and start time when herdr names none | — (needs herdr's name) | ✓ | ✓ | ✓ | ✓ | ✓ |
| Earlier messages on ask | ✓ | ✓ | not needed (whole DB) | not needed (whole DB) | ✓ | ✓ |
| Thinking, tool and edit-diff rows | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Subagents folded into a card | ✓ (subagent files) | ✓ (each child's own rollout) | ✓ | ✓ (each subagent's own `store.db`) | — (pi has none) | ✓ |
| Plan cards | ✓ `ExitPlanMode` and plans file | ✓ `<proposed_plan>` | ✓ the Plan agent's answer | ✓ `CreatePlan` | — (pi has no plan mode) | ✓ `implementation_plan.md` written for review |
| Plan review tab with comments | ✓ | ✓ | ✓ | ✓ | — | ✓ |
| How a review is sent back | deny with the comments | line naming a file | line naming a file | line naming a file | — | line naming a file |
| A line typed on the plan menu leaves it first | not needed | ✓ Esc | not needed (no plan menu) | ✓ `p` | — | not checked |
| Live events (tool running, turn end) | hooks | hooks | TUI plugin | hooks | extension | hooks |
| Allow/Deny from the chat | ✓ | ✓ | ✓ | — (hooks can't allow) | no asks (pi asks no permissions) | — (hook can't tell an ask) |
| Native question cards (AskUserQuestion, `question`) | ✓ | — | ✓ (through the plugin) | — | — | — |
| Waiting panel (menu read off the screen) | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `/` menu, built-in commands | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `/` menu, commands found on disk | commands, skills, plugins | prompts, skills (as `$name` mentions) | command dirs, `opencode.json` | `.cursor` and `.claude` commands, skills | prompts, skills (no extension commands) | skills, including plugins' |
| `/btw` side panel | ✓ | — (CLI has no `/btw`) | ✓ | ✓ | — (CLI has no `/btw`) | ✓ |
| Prompt suggestion (Left fills it) | ✓ | — | — | — | — | — |
| Model picker | gerdr's list, types `/model id` | agent's own menu, mirrored | agent's own menu, mirrored | gerdr's list, types `/model id` | agent's own menu, mirrored | agent's own menu, mirrored |
| Effort picker (Alt+Shift+E) | gerdr's list, types `/effort level` (low … max) | `/model`, then Enter on the current model: its effort step, mirrored | `/variants`, mirrored | — (the effort is part of the model's name) | `/thinking`, mirrored | `/effort` slider, mirrored as a list (← →) |
| Mode switcher (Shift+Tab) | Auto / Manual / Edits / Plan | Build / Plan | Build / Plan, plus the user's own agents | Agent / Plan / Debug / Ask | — | Auto / Plan / Default / Edits |
| Context "84k / 1M" | ✓ | ✓ | ✓ (window from `models.json`, else "context 76k") | ✓ | ✓ | ✓ (no window) |
| Compact button (Alt+Shift+C) | `/compact` | `/compact` | `/compact` | `/summarize` | `/compact` | `/compact` |

These work the same for all six: image paste, file attach, pinned prompt, the
↓ button, the working row with its turn clock, lines sent with Enter apart,
and markdown with tables, code blocks headed by their language with Copy,
italic, strike, alerts, file links and images. Both pickers show in the same panel over the reply box for every agent,
desktop and phone: gerdr's own list or the agent's menu read off its screen.
A bare `/model` sent from the reply box opens the model picker, as its button
does, and the agent's bare effort line (`/effort`, `/variants`, `/thinking`)
the effort picker. The phone shows the same rows through `src/phone.rs`, gated by the same
checks.

## Starting the agent

What gerdr does when it starts each agent: from the launcher, from a feature
stage, or from Discover (`src/cli_agents.rs`, `src/feature/agents.rs`,
`src/feature_agents.rs`, `src/switcher.rs`). T3 Code has a column here: it
has no chat, but stages run in it. Don't edit this table by hand: run
`the_chat_doc_says_how_agents_start` in `src/integrations/mod.rs` and paste
the table it prints.

<!-- launch:begin -->
| Starting it | Claude | Codex | OpenCode | Cursor | pi | agy | T3 |
|---|---|---|---|---|---|---|---|
| `command`: its program and `[agents]` key | `claude` | `codex` | `opencode` | `cursor-agent` | `pi` | `agy` | `t3` |
| `in_app`: starts as a draft in its app | — | — | — | — | — | — | ✓ |
| `adds_dirs`: `--add-dir`, told its first message | ✓ | ✓ | — | ✓ | — | — | — |
| `adds_roots`: each repository a folder of its own | — | — | — | ✓ | — | — | — |
| `asks_trust`: started with `--trust` | — | — | — | ✓ | — | — | — |
| `takes_model`: started on `--model` | ✓ | — | — | ✓ | — | — | — |
| `picks_model`: a stage's model is picked | ✓ | — | — | ✓ | — | — | ✓ |
| `takes_effort`: started on `--effort` | ✓ | — | — | — | — | — | — |
| `models_read`: its CLI lists its models | — | — | — | ✓ | — | — | — |
| `resumes`: its chat is gone back to | ✓ | — | — | ✓ | — | — | — |
| `retells_model`: told its model again then | — | — | — | ✓ | — | — | — |
| `runs_stages`: offered for a feature's stages | ✓ | — | — | ✓ | — | — | ✓ |
<!-- launch:end -->

| Feature | Claude | Codex | OpenCode | Cursor | pi | agy | T3 |
|---|---|---|---|---|---|---|---|
| Offered by the launcher once installed | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | once it ran here |
| Can run Discover (told what to do as it starts) | ✓ | ✓ | — | ✓ | — | — | — |
| Allowed into a feature's folders | `--settings` folders | `--add-dir` | docs link | `--add-dir`, plus each repository | docs link | docs link | — |
| How its chat's id is kept | `--session-id` of a new uuid | — | — | `create-chat` | — | — | its thread |
| Stage card names the model its chat ran on | ✓ (transcript) | — | — | ✓ (`store.db`) | — | — | its thread |
| Stage model picker offers | the aliases (Fable, Opus, Sonnet, Haiku) | — | — | `cursor-agent --list-models` | — | — | its threads' models, then its model list |
| A rerun leaves out its launcher's words | — | — | — | ✓ (node's flags and script) | — | — | — |
| Known by another name | — | — | `opencode.exe` | `agent`, by where it leads | — | — | — |

The agents gerdr has no integration of (Copilot, Amp, Qwen Code, Kimi, Grok,
Kiro, Cline, Mastra, Droid, Aider, Goose, Crush) start as OpenCode, pi and
agy do: their first message as the last argument, and no flag.

## Where each row is decided

Each row comes from `Integration` methods (`src/integrations/mod.rs`),
implemented in the agent's folder under `src/integrations/<agent>/`. The
shared engine reads what they give. `<agent>/` below is any agent's folder.

| Feature | Trait method | Agent files | Shared code |
|---|---|---|---|
| Where the chat is read from | `store`, `parser`, `db` | `<agent>/parse.rs`, `cursor/db.rs`, `opencode/db.rs` | `src/chat/tail.rs`, `src/chat/parse/mod.rs` |
| Finding by folder and start time | `guesses`, `find`, `find_pane` | `<agent>/find.rs` | `src/chat/source.rs`, `src/integrations/common/pick.rs` |
| Earlier messages on ask | `store` (`Lines`) | | `src/chat/tail.rs` |
| Thinking, tool and edit-diff rows | `Parser::line`, `Parser::rows` | `<agent>/parse.rs` | `src/integrations/common/build.rs` |
| Subagents | `subagents`, `Parser::subagent`, `Parser::take_subagent` | `claude/subagents.rs`, `antigravity/subagents.rs`, `codex/subagents.rs`, `opencode/db.rs`, `cursor/db.rs` | `src/integrations/common/files.rs` (`SubFiles`) |
| Plan cards | `parser` (`Builder::plan`, `plan_item`) | `claude/parse.rs` (`ExitPlanMode`), `codex/parse.rs` (`proposed_plan`), `cursor/parse.rs` (`CreatePlan`), `opencode/parse.rs` (Plan agent), `antigravity/parse.rs` (`RequestFeedback`) | `src/integrations/common/build.rs` |
| Plan review, and how it goes back | a live `Ask` with `plan` | `claude/live.rs` | `src/chat/plan_review.rs` (`send_plan_back`), `src/chat/view.rs` (`review_target`) |
| A line on the plan menu leaves it first | `plan_menu` | `codex/screen.rs`, `cursor/screen.rs` | `src/herdr.rs` (`plan_menu_key`) |
| Live events | `hook_command`, `run_hook`, `install_live` | `<agent>/live.rs`, `assets/opencode/gerdr-live/tui.js`, `assets/pi/gerdr-live.ts` | `src/chat/live.rs`, `src/integrations/common/hook.rs`, `src/integrations/common/install.rs` |
| Allow/Deny | a live `Ask` | `claude/live.rs`, `codex/live.rs`, `assets/opencode/gerdr-live/tui.js` | `src/chat/live.rs` |
| Question cards | a live `Ask` with `questions` | `claude/live.rs` | `src/chat/questions.rs` |
| Waiting panel | none, the same for all | | `src/chat/menu.rs` (`menu`) |
| `/` menu | `builtins`, `disk_commands` | `<agent>/commands.rs` | `src/chat/commands.rs` (`list`), `src/integrations/common/commands.rs` |
| `/btw` | `side_panel` (sets `Caps::side`) | `<agent>/screen.rs` | `src/chat/btw.rs` |
| Prompt suggestion | `suggests`, `suggestion` | `claude/screen.rs` | `src/chat/view.rs` |
| Model picker | `model_switch`, `offers`, `own_model`, `models_read`, `model_menu`, `model_on_screen` | `<agent>/screen.rs` | `src/chat/model.rs`, `src/chat/model_menu.rs`, `src/integrations/common/screen.rs` |
| Modes | `modes`, `mode_shown` | `<agent>/screen.rs` | `src/chat/mode.rs` |
| Context | `has_context`, `context_in`, `context` | `<agent>/stats.rs` | `src/ai_work/context.rs` |
| Launcher | `command`, `label`, `in_app` | `<agent>/mod.rs` | `src/cli_agents.rs` (`known`) |
| Command line of a stage | `adds_dirs`, `add_dirs`, `adds_roots`, `asks_trust`, `takes_model`, `takes_effort`, `new_chat` | `claude/launch.rs`, `cursor/launch.rs` | `src/feature/agents.rs` (`command_line`, `allowed_into`), `src/integrations/common/launch.rs` |
| Going back to a chat | `resumes`, `retells_model`, `takes_effort`, `launcher_script` | `cursor/launch.rs` | `src/feature/agents.rs` (`resume_base`, `rerun_argv`) |
| Stage chips and Discover | `runs_stages`, `picks_model`, `adds_dirs` | | `src/feature_agents.rs` |
| Stage model and effort pickers | `offers`, `models_read`, `list_models`, `model_hint`, `reading_hint`, `run_model`, `takes_effort`, `efforts` | `claude/launch.rs`, `cursor/launch.rs`, `t3/launch.rs` | `src/switcher.rs`, `src/stage_models.rs` |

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
- **Question cards:** Claude and OpenCode only. **Prompt suggestions:** Claude
  only.
- **Waiting panel:** it reads numbered menus marked `❯`, `›` or `>`. Its tests
  only use Claude menus, so other agents' approval menus may not read cleanly.
