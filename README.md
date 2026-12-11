# gerdr

gerdr is a nested Wayland compositor for working on code. It shows your
editor, terminals, coding agents and other apps together in one window.

A sidebar lists **workspaces**: project folders, grouped into **projects**.
Each workspace has tabs. A workspace's first tab tiles Zed (top 70%) over a
terminal (bottom 30%). Each tab after that starts with one terminal. Split
any pane right or down. The new half gets a terminal in the workspace
folder, or any other Wayland app you launch into it.

Terminals live in a [herdr](https://github.com/herdrdev/herdr) session of
gerdr's own. Shells, servers and agents keep running when gerdr quits, and
they come back when it starts again.

## What's in it

- **Agents.** Claude Code, Codex, Cursor's agent, OpenCode, pi, the
  Antigravity CLI and other agent CLIs on your `PATH` start from a
  workspace's AI button, each in its own tab. Running agents and Cursor
  chats show as sidebar cards, with a dot that says when one needs you. Any
  agent's pane shows as a chat in its place (prefix `E`, or its Chat
  button): read it, fold tool calls, reply and answer its menus. Its screen
  is a key away. Prefix `Alt+A` pauses every agent, and resumes them.
- **Repositories panel** (prefix `G`). Status of every repository in the
  workspace, one diff of all of them, staging, commits, stashes, a commit
  log and a branch picker. The diff has vim keys (search, yank, delete,
  restore) and review comments you can copy for an agent. A feature's
  worktrees sit folded under its heading. Ctrl+F filters the list by
  repository, feature or branch name.
- **Worktrees** (prefix `W`). Create, open, check out and delete git
  worktrees.
- **Inbox** (prefix `I`). One place for agents that wait on you, stage
  files to review, repositories to push or pull, pull requests, CI runs,
  tickets (GitHub, Linear), your own todos and errors from your services.
- **Features** (prefix `Shift+F`). Take a feature from discovery to a merged
  branch in nine stages, with agents doing the work. Each stage's agent,
  model, effort and machine are picked on its page. See
  [docs/features.md](docs/features.md).
- **Machines** (prefix `O`). Run a feature's agents, checks and sandbox on
  another computer over SSH, through its own herdr.
- **Shared projects.** A project's `.gerdr/project.toml`, in git, lets a
  teammate start it with the same workspaces, tabs and commands. See
  [docs/features.md](docs/features.md#shared-project-file).
- **AI work stats** (prefix `U`). What each feature's agents did: their
  chats, the lines typed into them, stage files and check logs, by feature,
  by agent and model, and by check. See [AI work](#ai-work).
- **Web panes.** gerdr's own extension lets it steer Chromium and Brave
  panes: back, forward, reload and copy the URL.
- **Kept apps.** Apps such as Cursor can keep running across gerdr restarts
  through [wprs](https://github.com/wayland-transpositor/wprs).
- **Web view.** `gerdr --web` serves a page of your features and agents
  to your phone over your tailnet, and notifies it while you are away. It
  works with no gerdr open on the desktop. See [docs/phone.md](docs/phone.md).

## Install

gerdr needs Linux with a Wayland desktop, herdr, Alacritty and Zed. Git,
the GitHub CLI and the agent CLIs are optional, as are a few more tools for
single features. [docs/install.md](docs/install.md) lists all of them, what
each is for, and the commands to install them on Fedora, Ubuntu and Arch
Linux.

Then build and install gerdr:

```sh
./install.sh
```

The script builds a release binary and installs it to `~/.local/bin/gerdr`.
It also adds a desktop entry and an icon under `~/.local/share`, so app
launchers list gerdr. It links `~/.local/bin/cursor-acp` to gerdr, for
Cursor over ACP, and restarts a running web view. Run it again to
update.

To build only:

```sh
cargo build --release
```

## Run

```text
usage: gerdr [--project <name>] [--attach] [--] [folder…]
  --project <name>  show this project (created if new)
  --attach          join a project even if another gerdr has it open
  --web [port]      serve the web view on localhost (default 8390); --phone too
  -h, --help        show this help
  -V, --version     show the version
```

Folders given on the command line open as workspaces. Each project can be
open in one gerdr at a time. Use `--attach` to join one that is already
open.

## Keys

Most actions are a prefix key, then one key. The prefix is `Ctrl+B` by
default. Press the prefix, then `?` to keep the full list on screen. A few
to start with:

| After the prefix | Action |
| --- | --- |
| `C` | Open a new tab |
| `V` / `-` | Split the pane right / down |
| `H` `J` `K` `L` | Focus the pane left / down / up / right |
| `X` | Close the pane |
| `Z` | Zoom the pane, or unzoom |
| `Shift+A` | Start an agent |
| `F` | Find and switch |
| `R` | Run an app in a split |
| `Shift+N` | Open a folder as a workspace |
| `Shift+P` | Choose a project |
| `G` / `W` / `I` | Open repositories / worktrees / inbox |
| `Shift+Q` | Quit |

## Configuration

Settings are in `$XDG_CONFIG_HOME/gerdr/config.toml`
(`~/.config/gerdr/config.toml` by default). gerdr runs without the file. An
example:

```toml
[keys]
prefix = "Ctrl+A"
new-tab = "t"

[apps]
# Run by `sh` in the workspace folder.
browser = "firefox http://localhost:3000"

[ui]
theme = "system"      # or "light" or "dark"
density = "compact"   # or "comfortable", the default
zoom = 1.25           # everything drawn bigger, panes too; Prefix Alt+= / Alt+- / Alt+0
text_size = 19        # gerdr's own text, 12 to 24 (17); Prefix Alt+Shift+= / - / 0

[agents]
claude = "claude --dangerously-skip-permissions"

[keep]
apps = ["cursor"]
```

The other sections:

- `[git]`: branch names that are one branch across repositories, and the
  branches listed first.
- `[machines]`: other computers gerdr reaches over SSH, by name.
- `[inbox]`: a Linear API key, and the teams whose issues show.
- `[services]`: which lines of your services' output count as errors.
- `[terminal]`: whether terminals reload their Alacritty config.
- `[fixes]`: the context sizes at which a fix round suggests a fresh agent.
- `[notifications]`: desktop notifications, how long they stay, and sounds.
- `[skills]`: the skills each feature stage's agent is told to work by, and
  the repository Install skills clones them from into gerdr's own folder.
- `[effort]`: the effort a new feature's stages start their agents on.

The example above and the comments at the top of `src/config.rs` and
`src/keys.rs` describe every key.

Other files:

- Projects: `~/.local/share/gerdr/projects/<id>.json`, and `state.json`
  beside that folder
- Log: `$XDG_STATE_HOME/gerdr/gerdr.log` (`~/.local/state/gerdr/gerdr.log`)

### AI work

gerdr keeps the AI work of every feature in
`~/.local/share/gerdr/ai-work/<project>/<feature>/`: what happened, the
prompts and files sent, stage files, check and setup logs, and a copy of
each agent's chat. It stays when the feature is removed. `index.sqlite`
in `ai-work/` is drawn from those files for the stats panel (prefix `U`,
Ctrl+R in it draws it again).

- It is private. Folders are 0700 and files 0600, as chats can hold
  secrets. Nothing of it is sent to worker machines. When you take a
  feature over from another machine, its AI work comes from there to this
  one.
- It grows. Chats are compressed. Most features take a few MB, a busy one
  tens of MB.
- Claude Code deletes its chats after 30 days unless `cleanupPeriodDays` is
  set in `~/.claude/settings.json`. gerdr copies them while it runs, so a
  chat is kept once gerdr has seen it.
- You choose what stays. The stats panel's Features tab shows what each
  feature's AI work takes on disk. Its trash button (or Shift+Del) deletes
  it on this machine, after asking. A feature still at work goes on
  keeping what its agents do from then on. A copy another machine kept
  stays there, and comes back here if you take the feature over from it.

## Docs

- [docs/install.md](docs/install.md): what to install, and fixes for common
  setup problems.
- [docs/features.md](docs/features.md): the feature workflow, stage by
  stage.
- [docs/phone.md](docs/phone.md): the web view.
- [docs/chat-agents.md](docs/chat-agents.md): what the chat view does for
  each agent CLI.
- [docs/agent-integrations.md](docs/agent-integrations.md): how agent CLIs
  plug into gerdr, for adding one.
- [docs/ux-conventions.md](docs/ux-conventions.md) and
  [docs/feature-checklist.md](docs/feature-checklist.md): the UX rules
  gerdr follows, and a checklist for each new feature.
- [docs/adr/](docs/adr/): decisions that are hard to reverse.
- [GLOSSARY.md](GLOSSARY.md): the project's terms.

## Development

```sh
cargo test
```

`cargo build --no-default-features` builds a gerdr with no window, for
`gerdr --flow` and `gerdr --web` only. `./check-headless.sh` checks it.

To try a change at near-release speed, `cargo build --profile fast` builds
`target/fast/gerdr`. After a one-file change it rebuilds in about a
quarter of the time. Its painting is about twice as slow as release, so
install with `install.sh`.

To compare how much two builds draw, start each with `GERDR_BENCH=<file>`:
every second gerdr writes a JSON line there with its frames, those that
changed pixels, and the time spent building and drawing them
(`src/bench.rs` lists the fields).

## License

MIT. See [LICENSE](LICENSE). The agent logos in `assets/agents/` keep their
own license (see `assets/agents/LICENSE`).
